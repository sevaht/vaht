//! What the Interface tab decides beside what it does as the Style tab does: the
//! interface settings (02 §10.3), as the interface variant being edited has
//! them.

use serde_json::Value;
use vaht_ipc::interface::{self, InterfaceKey};
use vaht_ipc::{
    ConfigEdit, InterfaceSettings, InterfaceVariantEdit, InterfaceVariantName, UsesOfRemoved,
    VariantFamily as _,
};
use vaht_settings_model::Setting;
use vaht_settings_model::outputs::interface_variant_changes::{
    self, InterfaceVariantChange, settings_of,
};
use vaht_settings_model::outputs::summary::value_words;

use super::variants::{ChosenVariant, TabVariant, VariantNaming};
use super::{Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// One interface setting's row of the tab.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InterfaceRow {
    /// The interface key.
    pub(crate) key: InterfaceKey,
    /// The table it is under: "Taskbar".
    pub(crate) heading: String,
    /// What names it, by the tables it is in below the heading too ("Frame:
    /// Handle").
    pub(crate) title: String,
    /// What it is for, said once for a row of one setting.
    pub(crate) description: Option<String>,
    /// The settings at it or inside it, at their keys within a variant: one, or
    /// a table's.
    pub(crate) settings: Vec<Setting>,
}

/// The interface settings as the variant edited has them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShownInterface {
    /// Each setting.
    settings: InterfaceSettings,
    /// Those it says itself.
    own: InterfaceSettings,
    /// Each as its parent has it; none for the built-in one.
    inherited: Option<InterfaceSettings>,
}

impl ShownInterface {
    /// Returns what the setting at `key`, or the part of one there, is.
    pub(crate) fn at<Part: AsRef<str>>(&self, key: &[Part]) -> Option<&Value> {
        self.settings.get(key)
    }

    /// Returns whether the variant says the setting at `key` itself.
    pub(crate) fn is_own(&self, key: InterfaceKey) -> bool {
        self.own.get(key).is_some()
    }

    /// Returns what the parent has at `key`, in words; none for the built-in
    /// variant.
    pub(crate) fn inherited(&self, key: InterfaceKey) -> Option<String> {
        self.inherited.as_ref()?.get(key).map(value_words)
    }
}

impl TabVariant for InterfaceVariantName {
    fn chosen<L: Link>(state: &Outputs<L>) -> Option<&ChosenVariant<Self>> {
        state.chosen_interface_variant.as_ref()
    }

    fn choose<L: Link>(state: &mut Outputs<L>, chosen: Option<ChosenVariant<Self>>) {
        state.chosen_interface_variant = chosen;
    }

    fn all<L: Link>(state: &Outputs<L>) -> Vec<Self> {
        let shown = state.model.shown_interface_with_variants();
        shown.variants.names().collect()
    }

    fn title<L: Link>(&self, _state: &Outputs<L>) -> String {
        self.title_beside().to_owned()
    }

    fn title_beside(&self) -> &str {
        Self::title(self)
    }

    fn naming(naming: VariantNaming<Self>, typed: String) -> Naming {
        Naming::InterfaceVariant(naming, typed)
    }

    fn renaming(&self, name: &str) -> Option<Command> {
        (!self.is_built_in()).then(|| {
            Command::EditInterfaceVariant(InterfaceVariantEdit::Rename {
                from: self.clone(),
                to: Self::named(name),
            })
        })
    }

    fn removing(&self) -> Option<Command> {
        (!self.is_built_in()).then(|| {
            Command::EditInterfaceVariant(InterfaceVariantEdit::Remove {
                name: self.clone(),
                uses: UsesOfRemoved::UseParent,
            })
        })
    }

    fn taken_on<L: Link>(&self, state: &Outputs<L>) -> Vec<String> {
        let variants = state.model.shown_interface_with_variants().variants;
        interface_variant_changes::absorbed(&variants, self)
            .into_iter()
            .map(|key| state.interface_title(key))
            .collect()
    }
}

impl<L: Link> Outputs<L> {
    /// Returns the interface settings' rows, in the order shown; none until
    /// vaht has described the settings.
    pub(crate) fn interface_rows(&self) -> Vec<InterfaceRow> {
        let Some(form) = &self.interface_form else {
            return Vec::new();
        };
        interface::KEYS
            .into_iter()
            .filter_map(|key| {
                let settings: Vec<Setting> =
                    form.settings_within(key).into_iter().cloned().collect();
                let labels = form.labels_along(key);
                let heading = labels.first().filter(|_| !settings.is_empty())?.clone();
                let description = match settings.as_slice() {
                    [setting] if !setting.description.is_empty() => {
                        Some(setting.description.clone())
                    }
                    _ => None,
                };
                Some(InterfaceRow {
                    key,
                    heading,
                    title: labels.get(1..).unwrap_or_default().join(": "),
                    description,
                    settings,
                })
            })
            .collect()
    }

    /// Returns every interface setting as the built-in variant has it; none
    /// until vaht has described the settings.
    fn built_in_interface(&self) -> InterfaceSettings {
        let mut built_in = InterfaceSettings::default();
        if let Some(form) = &self.interface_form {
            for key in interface::KEYS {
                if let Some(default) = form.default_at(key) {
                    built_in.set(key, default);
                }
            }
        }
        built_in
    }

    /// Returns the interface settings as the variant edited has them.
    pub(crate) fn edited_interface(&self) -> ShownInterface {
        let variants = self.model.shown_interface_with_variants().variants;
        let built_in = self.built_in_interface();
        let edited: InterfaceVariantName = self.edited_variant();
        ShownInterface {
            settings: settings_of(&variants, &built_in, &edited),
            own: variants
                .get(&edited)
                .map(|variant| variant.settings.clone())
                .unwrap_or_default(),
            inherited: variants
                .parent_of(&edited)
                .map(|parent| settings_of(&variants, &built_in, &parent)),
        }
    }

    /// Makes `edit`, of a setting at its key within a variant, to the interface
    /// variant edited.
    pub(crate) fn edit_interface_setting(&mut self, edit: &ConfigEdit) {
        let variants = self.model.shown_interface_with_variants().variants;
        let edited: InterfaceVariantName = self.edited_variant();
        let change = interface_variant_changes::setting_change(
            &variants,
            &self.built_in_interface(),
            &edited,
            edit,
        );
        if let Some(change) = change {
            self.change_variant::<InterfaceVariantName>(change);
        }
    }

    /// Has the interface variant edited leave the setting at `key` to its
    /// parent.
    pub(crate) fn reset_interface_setting(&mut self, key: InterfaceKey) {
        self.change_variant::<InterfaceVariantName>(InterfaceVariantChange::Setting {
            key,
            value: None,
        });
    }

    /// Returns whether the interface variant edited says anything itself, which
    /// a reset takes out.
    pub(crate) fn can_reset_interface_variant(&self) -> bool {
        !self.edited_interface().own.is_empty()
    }

    /// Returns what the tab calls the interface setting at `key`.
    ///
    /// It is the tables it is in, then its own name ("Windows: Frame:
    /// Handle").
    fn interface_title(&self, key: InterfaceKey) -> String {
        self.interface_form
            .as_ref()
            .map_or_else(|| key.join("."), |form| form.labels_along(key).join(": "))
    }
}
