//! Renaming and removing style variants, which the settings and the output
//! profiles name (02 §10.4).

use vaht_ipc::{
    ConfigEdit, ConfigFile, ConfigPath, Look, LookWithVariants, Scope, StyleBase, StyleVariantEdit,
    StyleVariants,
};

use crate::Compositor;

/// Where something names a style variant.
#[derive(Debug)]
struct StyleVariantUse {
    /// The output profile whose look does; none for the settings' own.
    profile: Option<String>,
    /// The scope that starts from it.
    scope: Scope,
}

impl StyleVariantUse {
    /// Returns it as a person is told: `DP-2 in the profile "office"`.
    fn title(&self) -> String {
        let scope = match (&self.scope.output, self.scope.workspace) {
            (None, None) => "the default".to_owned(),
            (None, Some(number)) => format!("workspace {number}"),
            (Some(connector), None) => connector.clone(),
            (Some(connector), Some(number)) => format!("{connector} on workspace {number}"),
        };
        match &self.profile {
            Some(profile) => format!("{scope} in the profile \"{profile}\""),
            None => format!("{scope} in the settings"),
        }
    }

    /// Returns the key that names the variant, in `settings.toml` or within
    /// the profile.
    fn key(&self) -> ConfigPath {
        let key = self
            .scope
            .look_key(&["style_variant"])
            .expect("a setting within any scope's choice is named");
        if self.profile.is_none() {
            return key;
        }
        let parts = std::iter::once("look".to_owned())
            .chain(key.parts().iter().cloned())
            .collect();
        ConfigPath::from_parts(parts).expect("each part has a name")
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
                self.rename_style_variant(&StyleBase::variant(style, from), to.trim())?;
            }
            StyleVariantEdit::Remove { style, name } => {
                self.remove_style_variant(&StyleBase::variant(style, name))?;
            }
        }
        self.reload_configuration();
        Ok(())
    }

    /// Writes the variant `base` as `to`, has all that names it name that, then
    /// takes the old one away.
    ///
    /// Stopped between two files, everything still names a variant there is.
    fn rename_style_variant(&mut self, base: &StyleBase, to: &str) -> Result<(), String> {
        StyleVariants::check_name(to).map_err(|error| error.to_string())?;
        let renamed = StyleBase::variant(&base.style, to);
        if renamed == *base {
            return Ok(());
        }
        let variants = &self.config.settings.style_variants;
        let old_key = self.key_of_style_variant(base)?;
        if variants.get(&renamed).is_some() {
            return Err(format!("there is a style variant {renamed} already"));
        }
        let variant = toml::Value::try_from(variants.get(base))
            .map_err(|error| error.to_string())?
            .to_string();
        let new_key = StyleVariants::key_of(&renamed)
            .ok_or_else(|| format!("{renamed} cannot be written"))?;
        let uses = self.uses_of_style_variant(base);
        let new_name = toml::Value::String(to.to_owned()).to_string();
        let keys_in_settings: Vec<ConfigPath> = uses
            .iter()
            .filter(|found| found.profile.is_none())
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
        if uses.iter().any(|found| found.profile.is_some()) {
            self.change_profiles(|profiles| {
                uses.iter()
                    .filter_map(|found| Some((found.profile.as_ref()?, found.key())))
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

    /// Takes the variant `base` out of the settings, if nothing names it.
    fn remove_style_variant(&self, base: &StyleBase) -> Result<(), String> {
        let key = self.key_of_style_variant(base)?;
        let uses: Vec<String> = self
            .uses_of_style_variant(base)
            .iter()
            .map(StyleVariantUse::title)
            .collect();
        if !uses.is_empty() {
            return Err(format!(
                "{base} is in use: {} starts from it. Choose another there first",
                uses.join(", ")
            ));
        }
        self.config_state
            .source
            .write_settings(&[(&key, None)])
            .map_err(|error| error.to_string())
    }

    /// Returns the key of the variant `base`, or that there is none.
    fn key_of_style_variant(&self, base: &StyleBase) -> Result<ConfigPath, String> {
        self.config
            .settings
            .style_variants
            .get(base)
            .and_then(|_| StyleVariants::key_of(base))
            .ok_or_else(|| format!("there is no style variant {base}"))
    }

    /// Returns what names the variant `base`: the settings' own look, and each
    /// output profile's.
    fn uses_of_style_variant(&self, base: &StyleBase) -> Vec<StyleVariantUse> {
        let uses_in = |look: &Look, profile: Option<&str>| -> Vec<StyleVariantUse> {
            // What a scope starts from is told by names alone.
            LookWithVariants {
                look: look.clone(),
                variants: StyleVariants::default(),
            }
            .scopes_starting_from(base)
            .into_iter()
            .map(|scope| StyleVariantUse {
                profile: profile.map(str::to_owned),
                scope,
            })
            .collect()
        };
        let profiles = self.config.outputs.profiles();
        uses_in(&self.general_look(), None)
            .into_iter()
            .chain(profiles.iter().flat_map(|profile| {
                profile
                    .look()
                    .map(|look| uses_in(look, Some(profile.name())))
                    .unwrap_or_default()
            }))
            .collect()
    }
}
