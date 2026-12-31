//! The Style tab.
//!
//! It has the colors every program prefers, which no output has its own of,
//! then where a change goes, the workspace chosen, and side by side the
//! Default look and the selected output's. Each shows what it starts from, a
//! style, a variant of one or the Default's, and the options of that style.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scoped as _;
use vaht_ipc::{DialogTheme, LookChoice, Scope, StyleBase};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::look_changes::{LookChange, ShownOption};
use vaht_settings_model::outputs::scoped::{ColumnState, scope_name};

use super::OutputsWindow;
use super::scoped::{
    AlsoSet, DEFAULT_SAYS, Side, TargetNote, WorkspaceRow, changed_in, columns_grid,
};
use super::style_options::{OptionControl, OptionShape, choose_option};
use super::style_variants::StyleVariantButtons;
use crate::color_preference::ColorPreferenceRow;
use crate::gtk_themes;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, column, labeled_by, row};

/// The heading of the options in no group.
const NO_GROUP: &str = "General";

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
    /// The scope's name.
    name: gtk::Label,
    /// What the Default is for, or whether an output has choices of its own.
    says: gtk::Label,
    /// What can be changed.
    controls: gtk::Box,
    /// What it starts from.
    base: ChoiceList<Option<StyleBase>>,
    /// What is done with style variants.
    variants: StyleVariantButtons,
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
    /// Puts each option back to what the scope starts from has.
    reset: gtk::Button,
    /// Where the options go.
    options: gtk::Box,
    /// What sets each option, in their order, as made.
    option_controls: RefCell<Vec<OptionControl>>,
    /// What the options were made of.
    options_made: RefCell<Vec<ShownOption>>,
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
        let name = widgets::strong("");
        let says = widgets::dim("");
        grid.attach(&name, side.column(), 0, 1, 1);
        grid.attach(&says, side.column(), 1, 1, 1);
        let controls = column();
        let weak = Weak::clone(window);
        let base = ChoiceList::new(move |base: Option<StyleBase>| {
            changed_in(&weak, side, |state, scope| {
                state.change_look(scope, LookChange::Base(base));
            });
        });
        base.widget()
            .set_tooltip_text(Some("Choosing another drops the options chosen below"));
        controls.append(&named("Base:", base.widget()));
        let variants = StyleVariantButtons::new(window, side);
        controls.append(variants.widget());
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
        let reset = gtk::Button::new();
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
        grid.attach(&controls, side.column(), 2, 1, 1);
        Self {
            side,
            name,
            says,
            controls,
            base,
            variants,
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
        let scope = self.side.scope(state);
        self.name.set_visible(scope.is_some());
        self.says.set_visible(scope.is_some());
        self.controls.set_visible(scope.is_some());
        let Some(scope) = scope else {
            return;
        };
        let (column_state, shown) = state.look_column(&scope);
        self.name.set_label(&scope_name(&scope));
        self.says.set_label(&match column_state {
            ColumnState::Own if scope.is_everywhere() => DEFAULT_SAYS.to_owned(),
            ColumnState::Own => "Has choices of its own.".to_owned(),
            ColumnState::FallsBack(found) => format!("As {} in everything.", scope_name(&found)),
        });
        let bases = state
            .bases_offered(&scope)
            .into_iter()
            .map(|offered| Choice::of(offered.base, offered.title))
            .collect();
        self.base.show(bases, &state.base_shown(&scope));
        self.variants.show(state);
        let theme_title = state.theme_match_title(&scope);
        let themes = state
            .dialog_themes_offered(&scope, &self.installed_themes)
            .into_iter()
            .map(|theme| {
                let title = theme.as_ref().map_or_else(
                    || theme_title.clone().unwrap_or_default(),
                    gtk_themes::title,
                );
                Choice::of(theme, title)
            })
            .collect();
        self.theme.show(themes, &state.dialog_theme_shown(&scope));
        let match_title = state.match_title(&scope);
        self.reset.set_label(&match_title.map_or_else(
            || "Reset options to the style's own".to_owned(),
            |title| format!("{title} in every option"),
        ));
        self.show_options(state, &scope, &shown);
    }

    /// Shows the options of the style `shown` names, as `scope`'s look has them.
    fn show_options(&self, state: &Outputs<VahtLink>, scope: &Scope, shown: &LookChoice) {
        let is_newer = state.has_newer_options(shown);
        self.newer.set_visible(is_newer);
        if is_newer && let Some(said) = self.newer.first_child().and_downcast::<gtk::Label>() {
            said.set_label(&format!(
                "The file of style {} changed.",
                shown.style_name()
            ));
        }
        let options = match state.style_options(scope) {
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
            .set_sensitive(options.iter().any(ShownOption::is_chosen));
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
    fn make_options(&self, options: &[ShownOption]) {
        let side = self.side;
        let mut controls = Vec::new();
        widgets::rebuild(&self.options, |holder| {
            // A heading where the options' group changes: the options are
            // in the order the style gives, so a group's are together.
            let mut group: Option<Option<&str>> = None;
            for shown in options {
                let option = &shown.option;
                if group != Some(option.group.as_deref()) {
                    group = Some(option.group.as_deref());
                    holder.append(&widgets::strong(
                        option.group.as_deref().unwrap_or(NO_GROUP),
                    ));
                }
                let weak = Weak::clone(&self.window);
                let name = option.name.clone();
                let control = OptionControl::new(shown, move |choice: Option<String>| {
                    changed_in(&weak, side, |state, scope| {
                        choose_option(state, scope, &name, choice.as_deref());
                    });
                });
                widgets::name(control.widget(), &format!("style-option-{}", option.name));
                let line = named(
                    option.label.as_deref().unwrap_or(&option.name),
                    control.widget(),
                );
                control.append_rest(&line);
                holder.append(&line);
                controls.push(control);
            }
        });
        self.option_controls.replace(controls);
        tracing::debug!("the options of a style can be set");
    }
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
