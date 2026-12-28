//! The Style tab.
//!
//! It has the colors every program prefers, which no output has its own of,
//! then where a change goes, the workspace chosen, and side by side the
//! Default style and the selected output's. Each shows its style and the
//! options that style offers, or which it shows without its own.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scoped as _;
use vaht_ipc::{DialogTheme, LookChoice, Scope, StyleOptionChoice, StyleOptionKind};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::look_changes::LookChange;
use vaht_settings_model::outputs::scoped::ColumnState;

use super::OutputsWindow;
use super::scoped::{
    AlsoSet, ColumnHead, Side, TargetNote, WorkspaceRow, changed_in, columns_grid,
};
use crate::color_preference::ColorPreferenceRow;
use crate::font_picker::FontPicker;
use crate::gtk_themes;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, column, labeled_by, row};

/// The heading of the options in no group.
const NO_GROUP: &str = "General";

/// What the list of themes calls leaving every output's choice to say.
const MATCH_DEFAULT: &str = "Match default";

/// The Style tab.
#[derive(Debug)]
pub(super) struct StyleTab {
    /// What holds it.
    root: gtk::Box,
    /// Where a change goes.
    target: TargetNote,
    /// The workspace the columns are for.
    workspace: WorkspaceRow,
    /// The Default's column, and the selected output's.
    columns: [StyleColumn; 2],
    /// The other scopes with their own.
    also_set: AlsoSet,
}

/// One scope's look.
#[derive(Debug)]
struct StyleColumn {
    /// Which column.
    side: Side,
    /// Its head.
    head: ColumnHead,
    /// What can be changed of its own look.
    controls: gtk::Box,
    /// Its style.
    style: ChoiceList<String>,
    /// The GTK theme of vaht's own windows.
    theme: ChoiceList<Option<DialogTheme>>,
    /// The GTK themes installed, as the window opened.
    installed_themes: Vec<String>,
    /// Says the style's file changed, with the button that shows its
    /// options anew.
    newer: gtk::Box,
    /// Says the options are being read, or why they cannot be, or that
    /// there are none.
    options_said: gtk::Label,
    /// Puts each option back to the style's own.
    reset: gtk::Button,
    /// Where the options go.
    options: gtk::Box,
    /// What sets each option, in their order, as made.
    option_controls: RefCell<Vec<OptionControl>>,
    /// What the options were made of.
    options_made: RefCell<Vec<StyleOptionChoice>>,
    /// The window, which the options change.
    window: Weak<OutputsWindow>,
}

impl StyleTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let target = TargetNote::new(window, Part::Style);
        let workspace = WorkspaceRow::new(window);
        let grid = columns_grid();
        let themes = gtk_themes::installed();
        let columns = Side::BOTH.map(|side| StyleColumn::new(window, side, &grid, themes.clone()));
        let also_set = AlsoSet::new(window);
        root.append(ColorPreferenceRow::new().widget());
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(target.widget());
        root.append(workspace.widget());
        root.append(&grid);
        root.append(also_set.widget());
        Self {
            root,
            target,
            workspace,
            columns,
            also_set,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.target.show(state);
        let look = state.model().shown_look();
        self.workspace.show(state, &look.workspaces_with_own());
        for column in &self.columns {
            column.show(state);
        }
        self.also_set.show(state.columns().also_set(&look));
    }
}

impl StyleColumn {
    /// Returns the column on `side` of `window`, placed in `grid`, offering
    /// the GTK themes `installed_themes` for vaht's windows.
    fn new(
        window: &Weak<OutputsWindow>,
        side: Side,
        grid: &gtk::Grid,
        installed_themes: Vec<String>,
    ) -> Self {
        let weak = Weak::clone(window);
        let head = ColumnHead::new("Own style", move |is_own| {
            changed_in(&weak, side, |state, scope| {
                state.set_look_own(scope, is_own);
            });
        });
        head.place(grid, side.column());
        let controls = column();
        let weak = Weak::clone(window);
        let style = ChoiceList::new(move |style: String| {
            changed_in(&weak, side, |state, scope| {
                state.change_look(scope, LookChange::Style(style));
            });
        });
        controls.append(&named("Style:", style.widget()));
        let weak = Weak::clone(window);
        let theme = ChoiceList::new(move |theme: Option<DialogTheme>| {
            changed_in(&weak, side, |state, scope| {
                state.change_look(scope, LookChange::DialogTheme(theme));
            });
        });
        controls.append(&named("Theme of vaht's windows:", theme.widget()));
        let newer = row();
        let changed_file = widgets::label("");
        changed_file.add_css_class("warning");
        let reload = gtk::Button::builder()
            .label("Reload options")
            .tooltip_text("Shows the style's options as its file has them now")
            .build();
        let weak = Weak::clone(window);
        reload.connect_clicked(move |_| {
            changed_in(&weak, side, |state, scope| {
                let (_, shown) = state.look_column(scope);
                state.show_newer_options(&shown);
            });
        });
        newer.append(&changed_file);
        newer.append(&reload);
        controls.append(&newer);
        let options_said = widgets::dim("");
        controls.append(&options_said);
        let reset = gtk::Button::with_label("Reset options to the style's own");
        reset.set_halign(gtk::Align::Start);
        let weak = Weak::clone(window);
        reset.connect_clicked(move |_| {
            changed_in(&weak, side, |state, scope| {
                state.change_look(scope, LookChange::ResetOptions);
            });
        });
        controls.append(&reset);
        let options = column();
        controls.append(&options);
        grid.attach(&controls, side.column(), 3, 1, 1);
        Self {
            side,
            head,
            controls,
            style,
            theme,
            installed_themes,
            newer,
            options_said,
            reset,
            options,
            option_controls: RefCell::default(),
            options_made: RefCell::default(),
            window: Weak::clone(window),
        }
    }

    /// Shows the look of the column's scope in `state`; nothing while it has
    /// none.
    fn show(&self, state: &Outputs<VahtLink>) {
        let Some(scope) = self.side.scope(state) else {
            self.head.name.set_visible(false);
            self.controls.set_visible(false);
            return;
        };
        self.head.name.set_visible(true);
        self.controls.set_visible(true);
        let (column_state, shown) = state.look_column(&scope);
        self.head.show(&scope, &column_state);
        self.controls
            .set_sensitive(column_state == ColumnState::Own);
        let now = Outputs::<VahtLink>::style_name(&shown).to_owned();
        let styles = state
            .styles()
            .iter()
            .map(|style| Choice::of(style.clone(), style))
            .collect();
        self.style.show(styles, &now);
        let themes =
            Outputs::<VahtLink>::dialog_themes_offered(&scope, &shown, &self.installed_themes)
                .into_iter()
                .map(|theme| {
                    let title = theme
                        .as_ref()
                        .map_or_else(|| MATCH_DEFAULT.to_owned(), gtk_themes::title);
                    Choice::of(theme, title)
                })
                .collect();
        self.theme.show(
            themes,
            &Outputs::<VahtLink>::dialog_theme_shown(&scope, &shown),
        );
        self.show_options(state, &shown);
    }

    /// Shows the options of the style `shown` names, as it chooses them.
    fn show_options(&self, state: &Outputs<VahtLink>, shown: &LookChoice) {
        let is_newer = state.has_newer_options(shown);
        self.newer.set_visible(is_newer);
        if is_newer && let Some(said) = self.newer.first_child().and_downcast::<gtk::Label>() {
            said.set_label(&format!(
                "The file of style {} changed.",
                Outputs::<VahtLink>::style_name(shown)
            ));
        }
        let options = match state.style_options(shown) {
            StyleOptions::Reading => Err("Reading the style's options…".to_owned()),
            StyleOptions::Unreadable(why) => Err(why),
            StyleOptions::Read(options) if options.is_empty() => {
                Err("The style has no options.".to_owned())
            }
            StyleOptions::Read(options) => Ok(options),
        };
        let options = match options {
            Ok(options) => options,
            Err(said) => {
                widgets::show_words(&self.options_said, Some(&said));
                self.reset.set_visible(false);
                widgets::clear(&self.options);
                self.option_controls.borrow_mut().clear();
                self.options_made.borrow_mut().clear();
                return;
            }
        };
        widgets::show_words(&self.options_said, None);
        self.reset.set_visible(true);
        self.reset
            .set_sensitive(options.iter().any(|option| option.chosen != option.default));
        let is_same = self
            .options_made
            .borrow()
            .iter()
            .map(OptionShape::of)
            .eq(options.iter().map(OptionShape::of));
        if !is_same {
            self.make_options(&options);
        }
        for (control, option) in self.option_controls.borrow().iter().zip(&options) {
            control.show(option);
        }
        options.clone_into(&mut self.options_made.borrow_mut());
    }

    /// Makes a control for each of `options`, under its group's heading, anew.
    fn make_options(&self, options: &[StyleOptionChoice]) {
        let side = self.side;
        let mut controls = Vec::new();
        widgets::rebuild(&self.options, |holder| {
            // A heading where the options' group changes: the options are
            // in the order the style gives, so a group's are together.
            let mut group: Option<Option<&str>> = None;
            for option in options {
                if group != Some(option.group.as_deref()) {
                    group = Some(option.group.as_deref());
                    holder.append(&widgets::strong(
                        option.group.as_deref().unwrap_or(NO_GROUP),
                    ));
                }
                let weak = Weak::clone(&self.window);
                let name = option.name.clone();
                let control = OptionControl::new(option.kind, move |choice: String| {
                    changed_in(&weak, side, |state, scope| {
                        choose_option(state, scope, &name, &choice);
                    });
                });
                widgets::name(control.widget(), &format!("style-option-{}", option.name));
                let line = named(
                    option.label.as_deref().unwrap_or(&option.name),
                    control.widget(),
                );
                if let OptionControl::Font(picker) = &control {
                    line.append(picker.missing());
                }
                holder.append(&line);
                controls.push(control);
            }
        });
        self.option_controls.replace(controls);
        tracing::debug!("the options of a style can be set");
    }
}

/// What sets an option of a style.
#[derive(Debug)]
enum OptionControl {
    /// The choices listed.
    List(ChoiceList<String>),
    /// The fonts there are.
    Font(FontPicker),
}

impl OptionControl {
    /// Returns what sets an option of `kind`, which calls `chosen` with what
    /// the person chooses.
    fn new(kind: StyleOptionKind, chosen: impl Fn(String) + 'static) -> Self {
        match kind {
            StyleOptionKind::Listed => Self::List(ChoiceList::with_headings(chosen)),
            StyleOptionKind::Font => Self::Font(FontPicker::new(chosen)),
        }
    }

    /// Returns its widget, to place in a window.
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::List(list) => list.widget().upcast_ref(),
            Self::Font(picker) => picker.widget().upcast_ref(),
        }
    }

    /// Shows `option` as it is chosen.
    fn show(&self, option: &StyleOptionChoice) {
        match self {
            Self::List(list) => list.show(option_choices(option), &option.chosen),
            Self::Font(picker) => picker.show(&option.chosen),
        }
    }
}

/// What an option's control is made of: it is made anew when that changes.
#[derive(Debug, PartialEq)]
struct OptionShape<'option> {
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
    /// Returns the shape of `option`.
    fn of(option: &'option StyleOptionChoice) -> Self {
        Self {
            name: &option.name,
            kind: option.kind,
            label: option.label.as_deref(),
            group: option.group.as_deref(),
        }
    }
}

/// Chooses `choice` of the option `name` of `scope`'s style in `state`.
fn choose_option(state: &mut Outputs<VahtLink>, scope: &Scope, name: &str, choice: &str) {
    let (_, shown) = state.look_column(scope);
    let StyleOptions::Read(options) = state.style_options(&shown) else {
        return;
    };
    if let Some(option) = options.iter().find(|option| option.name == name) {
        state.choose_option(scope, option, choice);
    }
}

/// Returns the entries of `option`'s list.
///
/// The default is first, then the choices in no group, then each group
/// under its heading.
fn option_choices(option: &StyleOptionChoice) -> Vec<Choice<String>> {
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
    let mut choices: Vec<Choice<String>> = Vec::new();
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

/// Returns a row of a label of `name` and `control`, which it names.
fn named(name: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let line = row();
    let label = widgets::label(name);
    labeled_by(control.upcast_ref::<gtk::Widget>(), &label);
    line.append(&label);
    line.append(control);
    line
}
