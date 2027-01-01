//! The files looks are made of, as clients list and change them (02 §10).

use std::collections::BTreeSet;

use vaht_ipc::{
    Look, ResolvedStyleVariant, Scoped as _, StyleFileDescription, StyleFileEdit, StyleFileName,
    StyleVariantName,
};

use crate::Compositor;
use crate::config::{StyleFile, StyleFiles};

impl Compositor {
    /// Returns every style and every choice of an option there is a file of.
    pub(crate) fn style_files(&self) -> Vec<StyleFileDescription> {
        let files = StyleFiles::new(self.config_state.source.directory());
        let in_use = self.style_files_in_use();
        files
            .names()
            .into_iter()
            .map(|name| StyleFileDescription {
                is_yours: files.is_yours(&name),
                is_installed: StyleFiles::is_installed(&name),
                is_in_use: in_use.contains(&name),
                name,
            })
            .collect()
    }

    /// Makes `edit` to the file `name`; the watch then draws with it.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person; no file changes then.
    pub(crate) fn edit_style_file(
        &self,
        name: &StyleFileName,
        edit: &StyleFileEdit,
    ) -> Result<(), String> {
        let files = StyleFiles::new(self.config_state.source.directory());
        let is_last = matches!(edit, StyleFileEdit::Remove {})
            && files.is_yours(name)
            && !StyleFiles::is_installed(name);
        if is_last && self.style_files_in_use().contains(name) {
            return Err(format!(
                "{name} is in use: choose another in the settings and the output profiles first"
            ));
        }
        files.edit(name, edit)
    }

    /// Returns the files the settings, their style variants and the output
    /// profiles choose.
    fn style_files_in_use(&self) -> BTreeSet<StyleFileName> {
        let directory = self.config_state.source.directory();
        let settings_look = self.general_look();
        let variants = &self.config.settings.style_variants;
        let looks = std::iter::once(&settings_look).chain(
            self.config
                .outputs
                .profiles()
                .iter()
                .filter_map(|profile| profile.look()),
        );
        let assigned = looks
            .flat_map(Look::choices)
            .map(|made| made.choice.variant());
        let mut names = BTreeSet::new();
        for variant in assigned.chain(variants.iter().map(|(name, _)| name)) {
            let ResolvedStyleVariant {
                name: StyleVariantName { style, .. },
                style_options,
                ..
            } = variants.resolved(&variant);
            names.extend(StyleFileName::of_style(&style));
            // One that cannot be read uses no choices.
            if let Ok(style) = StyleFile::load(directory, &style, &style_options) {
                names.extend(style.options().options.iter().filter_map(|option| {
                    StyleFileName::of_choice(option.library_name(), &option.chosen)
                }));
            }
        }
        names
    }
}
