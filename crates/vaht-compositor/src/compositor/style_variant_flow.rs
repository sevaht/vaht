//! Renaming and removing style variants, which the settings and the output
//! profiles name (02 §10.4).

use vaht_ipc::{
    ConfigEdit, ConfigFile, ConfigPath, Look, LookWithVariants, Scope, StyleVariantEdit,
    StyleVariantName, StyleVariants,
};

use crate::Compositor;

/// What names a style variant.
#[derive(Debug)]
enum StyleVariantUse {
    /// The settings' own look, for this scope.
    Settings(Scope),
    /// The look of an output profile.
    Profile {
        /// The profile's name.
        profile: String,
        /// The scope it is for.
        scope: Scope,
    },
    /// Another variant, whose parent it is.
    Variant(StyleVariantName),
}

impl StyleVariantUse {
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

    /// Returns the key that names the variant, in `settings.toml` or within the
    /// profile.
    fn key(&self) -> ConfigPath {
        let of_look = |scope: &Scope| {
            scope
                .look_key(&["style_variant"])
                .expect("a setting within any scope's choice is named")
        };
        match self {
            Self::Settings(scope) => of_look(scope),
            Self::Profile { scope, .. } => {
                let parts = std::iter::once("look".to_owned())
                    .chain(of_look(scope).parts().iter().cloned())
                    .collect();
                ConfigPath::from_parts(parts).expect("each part has a name")
            }
            Self::Variant(variant) => StyleVariants::key_of(variant, &["parent"])
                .expect("one with a parent is not built in"),
        }
    }

    /// Returns the profile it is in; none for one in the settings.
    fn profile(&self) -> Option<&str> {
        match self {
            Self::Profile { profile, .. } => Some(profile),
            Self::Settings(_) | Self::Variant(_) => None,
        }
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
        let changes = &self.config_state.changes;
        if changes.settings.has_any_changes() || changes.has_unsaved(ConfigFile::Outputs) {
            return Err("save or revert what is changed first".to_owned());
        }
        match edit {
            StyleVariantEdit::Rename { style, from, to } => {
                self.rename_style_variant(&StyleVariantName::named(style, from), to.trim())?;
            }
            StyleVariantEdit::Remove { style, name } => {
                self.remove_style_variant(&StyleVariantName::named(style, name))?;
            }
        }
        self.reload_configuration();
        Ok(())
    }

    /// Writes the variant `name` as `to`, has all that names it name that, then
    /// takes the old one away.
    ///
    /// Stopped between two files, everything still names a variant there is.
    fn rename_style_variant(&mut self, name: &StyleVariantName, to: &str) -> Result<(), String> {
        StyleVariants::check_name(to).map_err(|error| error.to_string())?;
        let renamed = StyleVariantName::named(&name.style, to);
        if renamed == *name {
            return Ok(());
        }
        let variants = &self.config.settings.style_variants;
        let old_key = self.key_of_style_variant(name)?;
        if variants.get(&renamed).is_some() {
            return Err(format!("there is a style variant {renamed} already"));
        }
        let variant = toml::Value::try_from(variants.get(name))
            .map_err(|error| error.to_string())?
            .to_string();
        let new_key = StyleVariants::key_of(&renamed, &[])
            .ok_or_else(|| format!("{renamed} cannot be written"))?;
        let uses = self.uses_of_style_variant(name);
        let new_name = toml::Value::String(to.to_owned()).to_string();
        let keys_in_settings: Vec<ConfigPath> = uses
            .iter()
            .filter(|found| found.profile().is_none())
            .map(StyleVariantUse::key)
            .collect();
        let written: Vec<(&ConfigPath, Option<&str>)> =
            std::iter::once((&new_key, Some(variant.as_str())))
                .chain(
                    keys_in_settings
                        .iter()
                        .map(|key| (key, Some(new_name.as_str()))),
                )
                .collect();
        let source = &self.config_state.source;
        source
            .write_settings(&written)
            .map_err(|error| error.to_string())?;
        if uses.iter().any(|found| found.profile().is_some()) {
            self.change_profiles(|profiles| {
                uses.iter()
                    .filter_map(|found| Some((found.profile()?, found.key())))
                    .try_for_each(|(profile, path)| {
                        let value = serde_json::Value::from(to);
                        profiles.change(profile, &[ConfigEdit::Set { path, value }])
                    })
            })?;
        }
        self.config_state
            .source
            .write_settings(&[(&old_key, None)])
            .map_err(|error| error.to_string())
    }

    /// Takes the variant `name` out of the settings, if nothing shows it and it is
    /// no other's parent.
    fn remove_style_variant(&self, name: &StyleVariantName) -> Result<(), String> {
        let key = self.key_of_style_variant(name)?;
        let uses: Vec<String> = self
            .uses_of_style_variant(name)
            .iter()
            .map(StyleVariantUse::title)
            .collect();
        if !uses.is_empty() {
            return Err(format!(
                "{name} is in use: {}. Choose another there first",
                uses.join(", ")
            ));
        }
        self.config_state
            .source
            .write_settings(&[(&key, None)])
            .map_err(|error| error.to_string())
    }

    /// Returns the key of the variant `name`, or that there is none.
    fn key_of_style_variant(&self, name: &StyleVariantName) -> Result<ConfigPath, String> {
        self.config
            .settings
            .style_variants
            .get(name)
            .and_then(|_| StyleVariants::key_of(name, &[]))
            .ok_or_else(|| format!("there is no style variant {name}"))
    }

    /// Returns what names the variant `name`: the settings' own look, each
    /// output profile's, and the variants whose parent it is.
    fn uses_of_style_variant(&self, name: &StyleVariantName) -> Vec<StyleVariantUse> {
        let scopes_in = |look: &Look| {
            LookWithVariants {
                look: look.clone(),
                ..LookWithVariants::default()
            }
            .scopes_assigned(name)
        };
        let of_profiles = self.config.outputs.profiles().iter().flat_map(|profile| {
            let scopes = profile.look().map(scopes_in).unwrap_or_default();
            scopes.into_iter().map(|scope| StyleVariantUse::Profile {
                profile: profile.name().to_owned(),
                scope,
            })
        });
        let children = self.config.settings.style_variants.children_of(name);
        scopes_in(&self.general_look())
            .into_iter()
            .map(StyleVariantUse::Settings)
            .chain(of_profiles)
            .chain(children.into_iter().map(StyleVariantUse::Variant))
            .collect()
    }
}
