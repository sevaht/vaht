//! The form: each section a part that opens, its settings each a control
//! with its name, and the tables of a setting that holds them by name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::{Section, Setting, SettingKind};

use super::{SettingsWindow, changed};
use crate::link::VahtLink;
use crate::setting_control::SettingControl;
use crate::settings::state::Settings;
use crate::widgets::{self, column, row};

/// How wide the field a table's name is typed in is, in characters.
const NAME_CHARACTERS: i32 = 20;

/// Which sections the person opened or closed, by where they are: kept
/// while the form is made anew.
pub(super) type Expanded = Rc<RefCell<HashMap<String, bool>>>;

/// A setting's control, as shown.
#[derive(Debug)]
pub(super) struct ShownSetting {
    /// The setting.
    setting: Setting,
    /// Its control.
    control: SettingControl,
    /// Says it is changed and not saved.
    unsaved: gtk::Label,
}

impl ShownSetting {
    /// Shows what `state` says of the setting.
    pub(super) fn show(&self, state: &Settings<VahtLink>) {
        self.control.show(
            state.shown_value(&self.setting),
            state.is_default(&self.setting),
            state.names_for(&self.setting),
        );
        self.unsaved.set_visible(state.is_unsaved(&self.setting));
    }
}

/// What the form is made from.
pub(super) struct Making<'made> {
    /// The window, which the controls tell their edits.
    pub window: &'made Weak<SettingsWindow>,
    /// What the window holds.
    pub state: &'made Settings<VahtLink>,
    /// Which sections the person opened or closed.
    pub expanded: &'made Expanded,
}

impl Making<'_> {
    /// Adds `section` to `holder`: its settings, then its sections, each
    /// closed unless the person opened it or a search narrows the form.
    /// Each control made is added to `made`.
    pub(super) fn section(
        &self,
        holder: &gtk::Box,
        section: &Section,
        made: &mut Vec<ShownSetting>,
    ) {
        let Some(editor) = self.state.editor() else {
            return;
        };
        // The names of one section are as wide as its widest, so the
        // controls start in a line.
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let mut group: Option<&str> = None;
        // In the order the schema has them.
        for setting in &section.settings {
            if !editor.is_shown(setting) {
                // Not found, or chosen in the Output settings window, as the
                // line along the top says.
                continue;
            }
            // Settings the schema groups are shown under a heading each.
            if setting.group.as_deref() != group
                && let Some(heading) = setting.group.as_deref()
            {
                let title = widgets::strong(heading);
                title.set_margin_top(crate::appearance::SPACING_PIXELS);
                holder.append(&title);
                holder.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            group = setting.group.as_deref();
            if let SettingKind::Scopes(template) = &setting.kind {
                self.scopes(holder, setting, template, made);
                continue;
            }
            made.push(self.setting(holder, setting, &names));
        }
        for inner in &section.sections {
            if !editor.has_shown_settings(inner) {
                continue;
            }
            let body = column();
            if !inner.description.is_empty() {
                body.append(&widgets::dim(&inner.description));
            }
            self.section(&body, inner, made);
            holder.append(&self.expander(&inner.label, &inner.path.join("."), &body, false));
        }
    }

    /// Adds the control of `setting` to `holder`, its name in `names`.
    fn setting(
        &self,
        holder: &gtk::Box,
        setting: &Setting,
        names: &gtk::SizeGroup,
    ) -> ShownSetting {
        let line = row();
        let name = widgets::label(&setting.label);
        name.set_valign(gtk::Align::Start);
        // The name is as high as a control's line, so it stands level with
        // it.
        name.set_margin_top(crate::appearance::SPACING_PIXELS);
        if !setting.description.is_empty() {
            name.set_tooltip_text(Some(&setting.description));
        }
        names.add_widget(&name);
        let weak = Weak::clone(self.window);
        let control = SettingControl::new(setting, &name, move |edit| {
            changed(&weak, |state| state.edit(edit));
        });
        widgets::name(control.widget(), &format!("setting-{}", setting.path));
        let unsaved = widgets::dim("unsaved");
        unsaved.set_valign(gtk::Align::Start);
        unsaved.set_margin_top(crate::appearance::SPACING_PIXELS);
        line.append(&name);
        line.append(control.widget());
        line.append(&unsaved);
        holder.append(&line);
        if !setting.description.is_empty() {
            let description = widgets::dim(&setting.description);
            description.set_margin_bottom(crate::appearance::SPACING_PIXELS);
            holder.append(&description);
        }
        ShownSetting {
            setting: setting.clone(),
            control,
            unsaved,
        }
    }

    /// Adds the tables `setting` holds by name (a device's settings) to
    /// `holder`: a section for each, made from `template`, to remove, and a
    /// name to add one by.
    fn scopes(
        &self,
        holder: &gtk::Box,
        setting: &Setting,
        template: &Section,
        made: &mut Vec<ShownSetting>,
    ) {
        let key = setting.path.to_string();
        let names = self.state.scope_names(setting);
        let body = column();
        if !setting.description.is_empty() {
            body.append(&widgets::dim(&setting.description));
        }
        for name in &names {
            let inner = column();
            let remove = gtk::Button::builder()
                .label("Remove")
                .tooltip_text(format!("Remove the settings of {name}"))
                .halign(gtk::Align::Start)
                .build();
            widgets::name(&remove, &format!("remove-{key}-{name}"));
            let weak = Weak::clone(self.window);
            let removed = setting.clone();
            let scope = name.clone();
            remove.connect_clicked(move |_| {
                changed(&weak, |state| state.remove_scope(&removed, &scope));
            });
            inner.append(&remove);
            self.section(&inner, &template.named(name), made);
            body.append(&self.expander(name, &format!("{key}.{name}"), &inner, false));
        }
        body.append(&self.adding(setting));
        holder.append(&self.expander(&setting.label, &key, &body, !names.is_empty()));
    }

    /// Returns the field a table of `setting` is named in to add it, with
    /// its Add button.
    fn adding(&self, setting: &Setting) -> gtk::Box {
        let line = row();
        let key = setting.path.to_string();
        let field = widgets::entry("", NAME_CHARACTERS);
        field.set_placeholder_text(Some("name to add"));
        widgets::named(&field, &format!("Name of the {} to add", setting.label));
        widgets::name(&field, &format!("add-name-{key}"));
        let add = gtk::Button::builder().label("Add").sensitive(false).build();
        widgets::name(&add, &format!("add-{key}"));
        let weak = Weak::clone(self.window);
        let checked = setting.clone();
        let button = add.downgrade();
        field.connect_changed(move |field| {
            if let (Some(window), Some(add)) = (weak.upgrade(), button.upgrade()) {
                add.set_sensitive(window.state.borrow().can_add_scope(&checked, &field.text()));
            }
        });
        let add_named = {
            let weak = Weak::clone(self.window);
            let added = setting.clone();
            let field = field.downgrade();
            move || {
                if let Some(field) = field.upgrade() {
                    let name = field.text();
                    changed(&weak, |state| state.add_scope(&added, &name));
                }
            }
        };
        let adding = add_named.clone();
        add.connect_clicked(move |_| adding());
        field.connect_activate(move |_| add_named());
        line.append(&field);
        line.append(&add);
        line
    }

    /// Returns a part that opens to show `body`, called `label`, at `key`:
    /// open while a search narrows the form, else as the person left it,
    /// else `is_open`.
    fn expander(&self, label: &str, key: &str, body: &gtk::Box, is_open: bool) -> gtk::Expander {
        body.set_margin_start(widgets::INDENT_PIXELS);
        let expander = gtk::Expander::builder().label(label).child(body).build();
        widgets::name(&expander, &format!("section-{key}"));
        let is_searching = self.state.is_searching();
        let was_open = self.expanded.borrow().get(key).copied();
        expander.set_expanded(is_searching || was_open.unwrap_or(is_open));
        if !is_searching {
            let opened = Rc::clone(self.expanded);
            let key = key.to_owned();
            expander.connect_expanded_notify(move |expander| {
                opened
                    .borrow_mut()
                    .insert(key.clone(), expander.is_expanded());
            });
        }
        expander
    }
}
