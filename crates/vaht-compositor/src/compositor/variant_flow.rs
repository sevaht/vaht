//! Renaming and removing style variants and interface variants, which the
//! settings and the output profiles name, and parting them from their parents
//! (02 §10.3, §10.4).

use serde_json::Value;
use vaht_ipc::{
    ConfigEdit, ConfigFile, ConfigPath, Interface, InterfaceVariantEdit, InterfaceVariantName,
    InterfaceVariants, InterfaceWithVariants, Look, LookWithVariants, Scope, StyleVariantEdit,
    StyleVariantName, StyleVariants, UsesOfRemoved, VariantFamily,
};

use crate::Compositor;
use crate::config::{OutputProfile, SettingChange};

/// Variants the settings and the output profiles name, of either kind.
trait NamedVariants: VariantFamily {
    /// What one is called to a person.
    const KIND: &'static str;

    /// The table of an output profile that holds what the settings have at
    /// their top; none where the keys are the same in both.
    const PROFILE_TABLE: Option<&'static str>;

    /// What says which variant shows where.
    type Shown;

    /// Returns the key of the setting `rest` of the variant `name`, or without
    /// one the variant's own; none for a built-in one.
    fn key_of(name: &Self::Name, rest: &[&str]) -> Option<ConfigPath>;

    /// Returns the key that names the variant `scope` shows.
    fn name_key(scope: &Scope) -> ConfigPath;

    /// Returns what is written to name `name`.
    fn written(name: &Self::Name) -> Value;

    /// Returns the edits that have `scope` show `name`.
    fn showing(scope: &Scope, name: &Self::Name) -> Vec<ConfigEdit>;

    /// Returns the scopes `shown` assigns `name` to.
    fn scopes_assigned(shown: &Self::Shown, name: &Self::Name) -> Vec<Scope>;

    /// Returns what the profile `profile` says shows where, if it does.
    fn of_profile(profile: &OutputProfile) -> Option<&Self::Shown>;

    /// Returns what the variant `name` says itself; none for a built-in one,
    /// and where there is no such variant.
    fn said(&self, name: &Self::Name) -> Option<Value>;

    /// Returns what `child` is to say once its parent is removed, to have all
    /// it has now.
    fn said_without_parent(&self, child: &Self::Name) -> Option<Value>;
}

impl NamedVariants for StyleVariants {
    const KIND: &'static str = "style variant";
    const PROFILE_TABLE: Option<&'static str> = Some("look");
    type Shown = Look;

    fn key_of(name: &StyleVariantName, rest: &[&str]) -> Option<ConfigPath> {
        Self::key_of(name, rest)
    }

    fn name_key(scope: &Scope) -> ConfigPath {
        scope
            .look_key(&["style_variant"])
            .expect("a setting within any scope's choice is named")
    }

    fn written(name: &StyleVariantName) -> Value {
        name.style_variant.clone().into()
    }

    fn showing(scope: &Scope, name: &StyleVariantName) -> Vec<ConfigEdit> {
        // The style is always said: a scope that said nothing would show a
        // wider one's.
        let style = ConfigEdit::Set {
            path: scope
                .look_key(&["style"])
                .expect("a setting within any scope's choice is named"),
            value: name.style.clone().into(),
        };
        let path = Self::name_key(scope);
        let variant = match &name.style_variant {
            Some(name) => ConfigEdit::Set {
                path,
                value: name.clone().into(),
            },
            None => ConfigEdit::Unset { path },
        };
        vec![style, variant]
    }

    fn scopes_assigned(shown: &Look, name: &StyleVariantName) -> Vec<Scope> {
        LookWithVariants {
            look: shown.clone(),
            ..LookWithVariants::default()
        }
        .scopes_assigned(name)
    }

    fn of_profile(profile: &OutputProfile) -> Option<&Look> {
        profile.look()
    }

    fn said(&self, name: &StyleVariantName) -> Option<Value> {
        serde_json::to_value(self.get(name)?).ok()
    }

    fn said_without_parent(&self, child: &StyleVariantName) -> Option<Value> {
        serde_json::to_value(self.without_parent(child)?).ok()
    }
}

impl NamedVariants for InterfaceVariants {
    const KIND: &'static str = "interface variant";
    const PROFILE_TABLE: Option<&'static str> = None;
    type Shown = Interface;

    fn key_of(name: &InterfaceVariantName, rest: &[&str]) -> Option<ConfigPath> {
        Self::key_of(name, rest)
    }

    fn name_key(scope: &Scope) -> ConfigPath {
        Interface::variant_key(scope)
    }

    fn written(name: &InterfaceVariantName) -> Value {
        name.as_str().into()
    }

    fn showing(scope: &Scope, name: &InterfaceVariantName) -> Vec<ConfigEdit> {
        vec![Interface::assigning(scope, Some(name))]
    }

    fn scopes_assigned(shown: &Interface, name: &InterfaceVariantName) -> Vec<Scope> {
        InterfaceWithVariants {
            interface: shown.clone(),
            ..InterfaceWithVariants::default()
        }
        .scopes_assigned(name)
    }

    fn of_profile(profile: &OutputProfile) -> Option<&Interface> {
        profile.interface()
    }

    fn said(&self, name: &InterfaceVariantName) -> Option<Value> {
        serde_json::to_value(self.get(name)?).ok()
    }

    fn said_without_parent(&self, child: &InterfaceVariantName) -> Option<Value> {
        serde_json::to_value(self.without_parent(child)?).ok()
    }
}

/// What names a variant.
#[derive(Debug)]
enum VariantUse<Name> {
    /// The settings' own, for this scope.
    Settings(Scope),
    /// An output profile.
    Profile {
        /// The profile's name.
        profile: String,
        /// The scope it is for.
        scope: Scope,
    },
    /// Another variant, whose parent it is.
    Variant(Name),
}

impl<Name: std::fmt::Display> VariantUse<Name> {
    /// Returns it as a person is told: `DP-2 in the profile "office" shows it`.
    fn title(&self) -> String {
        let place = |scope: &Scope| match (&scope.output, scope.workspace) {
            (None, None) => "the default".to_owned(),
            (None, Some(number)) => format!("workspace {number}"),
            (Some(connector), None) => connector.clone(),
            (Some(connector), Some(number)) => format!("{connector} on workspace {number}"),
        };
        match self {
            Self::Settings(scope) => format!("{} in the settings shows it", place(scope)),
            Self::Profile { profile, scope } => {
                format!("{} in the profile \"{profile}\" shows it", place(scope))
            }
            Self::Variant(variant) => format!("it is the parent of {variant}"),
        }
    }
}

/// The edits that have all that names a variant name another.
#[derive(Debug, Default)]
struct EditsOfUses {
    /// Those of `settings.toml`.
    of_settings: Vec<ConfigEdit>,
    /// Those of each output profile, by its name.
    of_profiles: Vec<(String, Vec<ConfigEdit>)>,
}

impl EditsOfUses {
    /// Returns the edits `of_scope` and `of_child` make of each of `uses`, of
    /// variants such as `Variants`.
    fn of<Variants: NamedVariants>(
        uses: &[VariantUse<Variants::Name>],
        of_scope: impl Fn(&Scope) -> Vec<ConfigEdit>,
        of_child: impl Fn(&Variants::Name) -> Option<ConfigEdit>,
    ) -> Self {
        let mut edits = Self::default();
        for found in uses {
            match found {
                VariantUse::Settings(scope) => edits.of_settings.extend(of_scope(scope)),
                VariantUse::Variant(child) => edits.of_settings.extend(of_child(child)),
                VariantUse::Profile { profile, scope } => {
                    let within = of_scope(scope)
                        .into_iter()
                        .map(|edit| match Variants::PROFILE_TABLE {
                            Some(table) => edit.within(table),
                            None => edit,
                        })
                        .collect();
                    edits.of_profiles.push((profile.clone(), within));
                }
            }
        }
        edits
    }
}

impl Compositor {
    /// Makes `edit` to the files, and reads them again.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person; no file changes then, but for one that
    /// cannot be written: a renamed variant is then there under both names.
    pub(crate) fn edit_style_variant(&mut self, edit: &StyleVariantEdit) -> Result<(), String> {
        let variants = self.config.settings.style_variants.clone();
        let shown = self.general_look();
        match edit {
            StyleVariantEdit::Rename { style, from, to } => {
                vaht_ipc::check_variant_name(to.trim()).map_err(|error| error.to_string())?;
                let [from, to] = [from, to.trim()].map(|name| StyleVariantName::named(style, name));
                self.rename_variant(&variants, &shown, (&from, &to))
            }
            StyleVariantEdit::AbsorbParent { style, name } => {
                self.absorb_parent(&variants, &StyleVariantName::named(style, name))
            }
            StyleVariantEdit::Remove { style, name, uses } => {
                let name = StyleVariantName::named(style, name);
                self.remove_variant(&variants, &shown, &name, *uses)
            }
        }
    }

    /// Makes `edit` to the files, and reads them again, as
    /// [`Self::edit_style_variant`] does.
    ///
    /// # Errors
    ///
    /// Returns why not, as that does.
    pub(crate) fn edit_interface_variant(
        &mut self,
        edit: &InterfaceVariantEdit,
    ) -> Result<(), String> {
        let variants = self.config.settings.interface_with_variants().variants;
        let shown = self.general_interface();
        match edit {
            InterfaceVariantEdit::Rename { from, to } => {
                let to = InterfaceVariantName::named(to.as_str().trim());
                InterfaceVariants::check_name(to.as_str()).map_err(|error| error.to_string())?;
                self.rename_variant(&variants, &shown, (from, &to))
            }
            InterfaceVariantEdit::AbsorbParent { name } => self.absorb_parent(&variants, name),
            InterfaceVariantEdit::Remove { name, uses } => {
                self.remove_variant(&variants, &shown, name, *uses)
            }
        }
    }

    /// Returns an error if anything is changed in place: what renames or removes
    /// a variant or a computer writes its files at once.
    pub(super) fn check_nothing_is_unsaved(&self) -> Result<(), String> {
        let changes = &self.config_state.changes;
        if changes.settings.has_any_changes() || changes.has_unsaved(ConfigFile::Outputs) {
            return Err("save or revert what is changed first".to_owned());
        }
        Ok(())
    }

    /// Writes the first of `names`, one of `variants`, as the second, has all
    /// that names it name that, then takes the old one away. `shown` is the
    /// settings' own.
    ///
    /// Stopped between two files, everything still names a variant there is.
    fn rename_variant<Variants: NamedVariants>(
        &mut self,
        variants: &Variants,
        shown: &Variants::Shown,
        (from, to): (&Variants::Name, &Variants::Name),
    ) -> Result<(), String> {
        self.check_nothing_is_unsaved()?;
        if from == to {
            return Ok(());
        }
        let (old_key, said) = Self::key_and_said(variants, from)?;
        if variants.contains(to) {
            return Err(format!(
                "there is {} {to} already",
                Self::article_and_kind::<Variants>()
            ));
        }
        let new_key = Variants::key_of(to, &[]).ok_or_else(|| format!("{to} cannot be written"))?;
        let naming = |path| ConfigEdit::Set {
            path,
            value: Variants::written(to),
        };
        let uses = self.uses_of_variant(variants, shown, from);
        let edits = EditsOfUses::of::<Variants>(
            &uses,
            |scope| vec![naming(Variants::name_key(scope))],
            |child| Variants::key_of(child, &["parent"]).map(naming),
        );
        let written: Vec<ConfigEdit> = std::iter::once(ConfigEdit::Set {
            path: new_key,
            value: said,
        })
        .chain(edits.of_settings)
        .collect();
        self.write_setting_edits(&written)?;
        self.write_profile_edits(&edits.of_profiles)?;
        self.write_setting_edits(&[ConfigEdit::Unset { path: old_key }])?;
        self.reload_configuration();
        Ok(())
    }

    /// Takes `name`, one of `variants`, out of the settings, once nothing uses
    /// it. `shown` is the settings' own.
    ///
    /// What does is parted from it, or keeps it from being removed, as `on_use`
    /// says: what shows it shows its parent, and a variant whose parent it is
    /// takes on all it had from it. Stopped between two files, everything still
    /// names a variant there is.
    fn remove_variant<Variants: NamedVariants>(
        &mut self,
        variants: &Variants,
        shown: &Variants::Shown,
        name: &Variants::Name,
        on_use: UsesOfRemoved,
    ) -> Result<(), String> {
        self.check_nothing_is_unsaved()?;
        let (key, _) = Self::key_and_said(variants, name)?;
        let uses = self.uses_of_variant(variants, shown, name);
        if on_use == UsesOfRemoved::Refuse && !uses.is_empty() {
            let uses: Vec<String> = uses.iter().map(VariantUse::title).collect();
            return Err(format!(
                "{name} is in use: {}. Choose another there first, or have all of it go by its \
                 parent",
                uses.join(", ")
            ));
        }
        let parent = variants.heir_of(name);
        let edits = EditsOfUses::of::<Variants>(
            &uses,
            |scope| Variants::showing(scope, &parent),
            |child| {
                Some(ConfigEdit::Set {
                    path: Variants::key_of(child, &[])?,
                    value: variants.said_without_parent(child)?,
                })
            },
        );
        self.write_profile_edits(&edits.of_profiles)?;
        self.write_setting_edits(&edits.of_settings)?;
        self.write_setting_edits(&[ConfigEdit::Unset { path: key }])?;
        self.reload_configuration();
        Ok(())
    }

    /// Has `name`, one of `variants`, say itself all it has from its parent, and
    /// have that one's parent.
    fn absorb_parent<Variants: NamedVariants>(
        &mut self,
        variants: &Variants,
        name: &Variants::Name,
    ) -> Result<(), String> {
        self.check_nothing_is_unsaved()?;
        let (path, _) = Self::key_and_said(variants, name)?;
        let value = variants.said_without_parent(name).ok_or_else(|| {
            format!("the parent of {name} is the built-in one, which cannot be absorbed")
        })?;
        self.write_setting_edits(&[ConfigEdit::Set { path, value }])?;
        self.reload_configuration();
        Ok(())
    }

    /// Returns what one of `Variants` is called, with its article.
    fn article_and_kind<Variants: NamedVariants>() -> String {
        let article = if Variants::KIND.starts_with('i') {
            "an"
        } else {
            "a"
        };
        format!("{article} {}", Variants::KIND)
    }

    /// Returns the key of `name`, one of `variants`, and what it says, or that
    /// there is none.
    fn key_and_said<Variants: NamedVariants>(
        variants: &Variants,
        name: &Variants::Name,
    ) -> Result<(ConfigPath, Value), String> {
        Variants::key_of(name, &[])
            .zip(variants.said(name))
            .ok_or_else(|| format!("there is no {} {name} to change", Variants::KIND))
    }

    /// Writes `edits` to `settings.toml`, all at once.
    fn write_setting_edits(&self, edits: &[ConfigEdit]) -> Result<(), String> {
        let values = edits
            .iter()
            .map(|edit| {
                let change = SettingChange::of_edit(edit)?;
                Ok(change.value().map(|value| value.to_string()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let written: Vec<(&ConfigPath, Option<&str>)> = edits
            .iter()
            .zip(&values)
            .map(|(edit, value)| (edit.path(), value.as_deref()))
            .collect();
        self.config_state
            .source
            .write_settings(&written)
            .map_err(|error| error.to_string())
    }

    /// Writes `edits`, each output profile's by its name, to `outputs.toml`, all
    /// at once.
    fn write_profile_edits(&mut self, edits: &[(String, Vec<ConfigEdit>)]) -> Result<(), String> {
        if edits.is_empty() {
            return Ok(());
        }
        self.change_profiles(|profiles| {
            edits
                .iter()
                .try_for_each(|(profile, edits)| profiles.change(profile, edits))
        })
    }

    /// Returns what names `name`, one of `variants`: the settings' own `shown`,
    /// each output profile, and the variants whose parent it is.
    fn uses_of_variant<Variants: NamedVariants>(
        &self,
        variants: &Variants,
        shown: &Variants::Shown,
        name: &Variants::Name,
    ) -> Vec<VariantUse<Variants::Name>> {
        let of_profiles = self.config.outputs.profiles().iter().flat_map(|profile| {
            let scopes = Variants::of_profile(profile)
                .map(|shown| Variants::scopes_assigned(shown, name))
                .unwrap_or_default();
            scopes.into_iter().map(|scope| VariantUse::Profile {
                profile: profile.name().to_owned(),
                scope,
            })
        });
        Variants::scopes_assigned(shown, name)
            .into_iter()
            .map(VariantUse::Settings)
            .chain(of_profiles)
            .chain(
                variants
                    .children_of(name)
                    .into_iter()
                    .map(VariantUse::Variant),
            )
            .collect()
    }
}
