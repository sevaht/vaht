//! The files looks are made of, as clients list and change them (02 §10).

use std::collections::BTreeSet;

use vaht_ipc::{
    Look, LookChoice, LookWithVariants, Scoped as _, StyleFileDescription, StyleFileEdit,
    StyleFileName,
};

use crate::Compositor;
use crate::config::{Looks, StyleFile, StyleFiles};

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
        let shown = looks.flat_map(|look: &Look| {
            let look = LookWithVariants {
                look: look.clone(),
                variants: variants.clone(),
            };
            let scopes = look.look.scopes();
            scopes.into_iter().map(move |scope| look.resolved(&scope))
        });
        let offered = variants.iter().map(|(base, variant)| LookChoice {
            style: Some(base.style),
            style_options: variant.style_options.clone(),
            ..LookChoice::default()
        });
        let mut names = BTreeSet::new();
        for choice in shown.chain(offered) {
            let style_name = Looks::style_name(&choice);
            names.extend(StyleFileName::of_style(style_name));
            // One that cannot be read uses no choices.
            if let Ok(style) = StyleFile::load(directory, style_name, &choice.style_options) {
                names.extend(style.options().options.iter().filter_map(|option| {
                    StyleFileName::of_choice(option.library_name(), &option.chosen)
                }));
            }
        }
        names
    }
}
