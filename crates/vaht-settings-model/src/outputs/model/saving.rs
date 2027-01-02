//! What the window has changed and not saved.
//!
//! It also says where a change of style or wallpaper goes, and what saving and
//! reverting do.

use vaht_ipc::{
    ConfigEdit, ConfigPath, Interface, InterfaceVariantName, InterfaceVariants,
    InterfaceWithVariants, Look, LookWithVariants, ProfileEdit, ProfileFields, ProfileLayout,
    StyleVariantName, StyleVariants, VariantFamily as _, Wallpapers,
};

use super::OutputsWindow;
use crate::outputs::variants::{NewVariantEdits, Variant, VariantUses};
use crate::outputs::{interface_variant_changes, look_changes, wallpaper_changes};

/// The look, wallpapers and interface variants vaht says there are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsNow {
    /// The look the outputs have now: the profile in use's, if it carries
    /// one, else the settings'.
    pub current_look: Look,
    /// The settings' own look, beneath the profile in use's.
    pub general_look: Look,
    /// The style variants there are, which any look may name.
    pub style_variants: VariantsNow<StyleVariants>,
    /// The wallpapers the outputs show now, as the look.
    pub current_wallpaper: Wallpapers,
    /// The settings' own wallpapers, beneath the profile in use's.
    pub general_wallpaper: Wallpapers,
    /// Whether the settings' own look is changed and not saved.
    pub is_look_unsaved: bool,
    /// Whether the settings' own wallpapers are changed and not saved.
    pub is_wallpaper_unsaved: bool,
    /// Which interface variant shows where now: as the profile in use says, if
    /// it carries that, else as the settings do.
    pub current_interface: Interface,
    /// As the settings say, beneath the profile in use.
    pub general_interface: Interface,
    /// The interface variants there are, which any of those may name.
    pub interface_variants: VariantsNow<InterfaceVariants>,
    /// Whether what the settings say of which interface variant shows where is
    /// changed and not saved.
    pub is_interface_unsaved: bool,
    /// Whether the picture outlines the selected output.
    pub outline: OutlineNow,
}

/// The variants of a kind there are, which are always the settings' own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VariantsNow<Variants> {
    /// They.
    pub all: Variants,
    /// Whether one is changed and not saved.
    pub is_unsaved: bool,
}

/// Whether the picture has a line around the selected output's frame, as vaht
/// says the settings have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutlineNow {
    /// Whether it does.
    pub is_on: bool,
    /// Whether that is changed and not saved.
    pub is_unsaved: bool,
}

impl OutlineNow {
    /// Returns the setting that says so.
    #[must_use]
    pub fn path() -> ConfigPath {
        ConfigPath::of_static(&["outputs_picture", "outline_selected"])
    }
}

/// A part of the settings a profile can carry beside its layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The look: the style and its options.
    Style,
    /// The wallpapers.
    Wallpaper,
    /// Which interface variant shows where.
    Interface,
}

/// What has been changed and not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsaved {
    /// The layout of the outputs.
    ///
    /// That is the outputs arranged and not applied, a profile not in use set
    /// up otherwise, or the outputs set up otherwise than the profile in use
    /// says.
    Layout,
    /// What the selected profile says besides its layout, style and
    /// wallpapers.
    Profile,
    /// The look: the settings' own, or the selected profile's.
    Style,
    /// The style variants, which are always the settings' own.
    StyleVariants,
    /// The wallpapers: the settings' own, or the selected profile's.
    Wallpaper,
    /// Which interface variant shows where: as the settings say, or the
    /// selected profile.
    Interface,
    /// The interface variants, which are always the settings' own.
    InterfaceVariants,
    /// Whether the picture outlines the selected output: always the settings'
    /// own.
    Outline,
}

/// Where a change of a part goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeTarget {
    /// Into the settings' own, which every output profile without its own
    /// shows: at once, and into `settings.toml` when saved.
    Settings,
    /// Into the selected profile's own.
    ///
    /// That is at once while it is in use, else kept by the window until the
    /// profile is saved.
    Profile,
}

/// Whether a profile carries a part of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    /// It does, starting as the one shown.
    AsShown,
    /// It does not: the outputs show the settings'.
    None,
}

/// What saving writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Saving {
    /// The edit of the selected profile, if one is selected.
    pub edit: Option<ProfileEdit>,
    /// Whether the selected profile is changed and not saved: whether the
    /// edit is to be made.
    pub profile: bool,
    /// What of the settings is changed, to be written into `settings.toml`.
    pub settings: SavingSettings,
    /// Whether anything is changed and not saved: whether saving is offered.
    pub has_changes: bool,
}

/// What saving writes into `settings.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavingSettings {
    /// Whether the default look, wallpapers or interface variants shown, or
    /// whether the picture outlines the selected output, are changed.
    pub defaults: bool,
    /// Whether the style variants are.
    pub style_variants: bool,
    /// Whether the interface variants are.
    pub interface_variants: bool,
}

impl SavingSettings {
    /// Returns whether anything of the settings is changed.
    #[must_use]
    pub const fn has_any(self) -> bool {
        self.defaults || self.style_variants || self.interface_variants
    }
}

/// What reverting asks of vaht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reverting {
    /// Whether vaht's changes of the settings are dropped.
    ///
    /// They are the settings' own look, wallpapers or interface variants shown,
    /// the variants, or what the profile in use carries.
    pub settings: bool,
    /// The profile in use, to apply again, if the outputs are set up
    /// otherwise than it says.
    pub profile: Option<String>,
}

impl OutputsWindow {
    /// Follows vaht saying what the look, wallpapers and interface variants are
    /// now.
    ///
    /// What it has not answered yet stays as the person changed it.
    pub fn read_settings(&mut self, now: SettingsNow) {
        self.settings_now = now;
        for edits in self.unanswered.clone() {
            self.show_changed(&edits);
        }
    }

    /// Follows `edits`, changes of the settings, being sent to vaht.
    ///
    /// They are shown made until it answers, so a control stays as the person
    /// left it meanwhile.
    pub fn settings_sent(&mut self, edits: Vec<ConfigEdit>) {
        self.show_changed(&edits);
        self.unanswered.push_back(edits);
    }

    /// Follows vaht answering the changes of the settings sent longest ago.
    ///
    /// What the settings then are, whether or not it made them, is read next.
    pub fn settings_answered(&mut self) {
        self.unanswered.pop_front();
    }

    /// Makes `edits` to the settings as they are shown.
    ///
    /// vaht makes a change to what the profile in use carries for as long as
    /// that is in use, and any other to the settings' own. One it would refuse
    /// changes nothing here.
    fn show_changed(&mut self, edits: &[ConfigEdit]) {
        /// Makes a change to the `current` settings, and to the `general` ones
        /// unless the profile in use carries its own; `apply` makes it.
        fn change<T>(
            [current, general]: [&mut T; 2],
            is_unsaved: &mut bool,
            is_carried: bool,
            apply: impl Fn(&T) -> Result<T, String>,
        ) {
            if let Ok(changed) = apply(current) {
                *current = changed;
            }
            if !is_carried && let Ok(changed) = apply(general) {
                *general = changed;
                *is_unsaved = true;
            }
        }

        let in_use = self
            .profiles
            .iter()
            .find(|profile| profile.is_applied)
            .map(|profile| &profile.fields);
        let of = |is_of: fn(&ConfigPath) -> bool| -> Vec<ConfigEdit> {
            edits
                .iter()
                .filter(|edit| is_of(edit.path()))
                .cloned()
                .collect()
        };
        let now = &mut self.settings_now;
        let look = of(ConfigPath::is_of_look);
        if !look.is_empty() {
            change(
                [&mut now.current_look, &mut now.general_look],
                &mut now.is_look_unsaved,
                in_use.is_some_and(|fields| fields.look.is_some()),
                |shown| look_changes::apply(shown, &look),
            );
        }
        let variants = of(ConfigPath::is_of_style_variant);
        if !variants.is_empty()
            && let Ok(changed) = StyleVariantName::apply(&now.style_variants.all, &variants)
        {
            now.style_variants = VariantsNow {
                all: changed,
                is_unsaved: true,
            };
        }
        let variants = of(ConfigPath::is_of_interface_variant);
        if !variants.is_empty()
            && let Ok(changed) = InterfaceVariantName::apply(&now.interface_variants.all, &variants)
        {
            now.interface_variants = VariantsNow {
                all: changed,
                is_unsaved: true,
            };
        }
        let wallpaper = of(ConfigPath::is_of_wallpaper);
        if !wallpaper.is_empty() {
            change(
                [&mut now.current_wallpaper, &mut now.general_wallpaper],
                &mut now.is_wallpaper_unsaved,
                in_use.is_some_and(|fields| fields.wallpaper.is_some()),
                |shown| wallpaper_changes::apply(shown, &wallpaper),
            );
        }
        let interface = of(ConfigPath::is_of_interface);
        if !interface.is_empty() {
            change(
                [&mut now.current_interface, &mut now.general_interface],
                &mut now.is_interface_unsaved,
                in_use.is_some_and(|fields| fields.interface.is_some()),
                |shown| interface_variant_changes::apply_to_shown(shown, &interface),
            );
        }
        let outline = edits
            .iter()
            .rfind(|edit| *edit.path() == OutlineNow::path());
        if let Some(edit) = outline {
            now.outline = OutlineNow {
                is_on: matches!(edit, ConfigEdit::Set { value, .. } if *value == true),
                is_unsaved: true,
            };
        }
    }

    /// Returns whether the picture has a line around the selected output's
    /// frame.
    #[must_use]
    pub const fn outlines_selected(&self) -> bool {
        self.settings_now.outline.is_on
    }

    /// Returns whether the selected profile carries `part`.
    fn carries(&self, part: Part) -> bool {
        let fields = self.fields();
        match part {
            Part::Style => fields.look.is_some(),
            Part::Wallpaper => fields.wallpaper.is_some(),
            Part::Interface => fields.interface.is_some(),
        }
    }

    /// Returns where a change of `part` goes: into the selected profile if it
    /// carries its own, else into the settings'.
    #[must_use]
    pub fn change_target(&self, part: Part) -> ChangeTarget {
        if self.selected_profile().is_some() && self.carries(part) {
            ChangeTarget::Profile
        } else {
            ChangeTarget::Settings
        }
    }

    /// Returns the look shown: the outputs' now, or what the profile not in
    /// use shown would give them.
    #[must_use]
    pub fn shown_look(&self) -> Look {
        if self.edits_live() {
            return self.settings_now.current_look.clone();
        }
        self.fields()
            .look
            .unwrap_or_else(|| self.settings_now.general_look.clone())
    }

    /// Returns the look shown, with the style variants it may name.
    #[must_use]
    pub fn shown_look_with_variants(&self) -> LookWithVariants {
        LookWithVariants {
            look: self.shown_look(),
            variants: self.settings_now.style_variants.all.clone(),
            displays: self.displays(),
        }
    }

    /// Returns the wallpapers shown, as [`Self::shown_look`] the look.
    #[must_use]
    pub fn shown_wallpapers(&self) -> Wallpapers {
        if self.edits_live() {
            return self.settings_now.current_wallpaper.clone();
        }
        self.fields()
            .wallpaper
            .map_or_else(|| self.settings_now.general_wallpaper.clone(), |own| *own)
    }

    /// Returns the settings as vaht says they are, with what it has yet to
    /// answer changed.
    pub(crate) const fn settings_now(&self) -> &SettingsNow {
        &self.settings_now
    }

    /// Returns which interface variant shows where, with the variants there are.
    #[must_use]
    pub fn shown_interface_with_variants(&self) -> InterfaceWithVariants {
        InterfaceWithVariants {
            interface: self.shown_interface(),
            variants: self.settings_now.interface_variants.all.clone(),
            displays: self.displays(),
        }
    }

    /// Returns which interface variant shows where, as [`Self::shown_look`] the
    /// look.
    #[must_use]
    pub fn shown_interface(&self) -> Interface {
        if self.edits_live() {
            return self.settings_now.current_interface.clone();
        }
        self.fields()
            .interface
            .map_or_else(|| self.settings_now.general_interface.clone(), |own| *own)
    }

    /// Has the selected profile carry `part` of its own, starting as the one
    /// shown, or not (`Carry::None`).
    pub fn set_carried(&mut self, part: Part, carry: Carry) {
        let mut fields = self.fields();
        match (part, carry) {
            (Part::Style, Carry::AsShown) => fields.look = Some(self.shown_look()),
            (Part::Style, Carry::None) => fields.look = None,
            (Part::Wallpaper, Carry::AsShown) => {
                fields.wallpaper = Some(Box::new(self.shown_wallpapers()));
            }
            (Part::Wallpaper, Carry::None) => fields.wallpaper = None,
            (Part::Interface, Carry::AsShown) => {
                fields.interface = Some(Box::new(self.shown_interface()));
            }
            (Part::Interface, Carry::None) => fields.interface = None,
        }
        self.set_fields(fields);
    }

    /// Returns whether a change of `part` is kept by the window: one of the
    /// profile not in use's own.
    fn keeps_changes_of(&self, part: Part) -> bool {
        !self.edits_live() && self.change_target(part) == ChangeTarget::Profile
    }

    /// Makes `edits` to the look shown, and returns those for vaht to make.
    ///
    /// None when they are the profile not in use's, which the window keeps
    /// until it is saved.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    pub fn edit_look(&mut self, edits: Vec<ConfigEdit>) -> Result<Vec<ConfigEdit>, String> {
        if !self.keeps_changes_of(Part::Style) {
            return Ok(edits);
        }
        let mut fields = self.fields();
        let own = fields.look.clone().unwrap_or_default();
        fields.look = Some(look_changes::apply(&own, &edits)?);
        self.set_fields(fields);
        Ok(Vec::new())
    }

    /// Makes the variant `new` edits in, and returns the edits for vaht to make.
    ///
    /// They are the variant's, and those of what shows it unless the window
    /// keeps them.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    pub fn add_variant<Name: Variant>(
        &mut self,
        new: NewVariantEdits,
    ) -> Result<Vec<ConfigEdit>, String> {
        let mut edits = new.variant;
        if !new.shown.is_empty() {
            edits.extend(Name::edit_shown(self, new.shown)?);
        }
        Ok(edits)
    }

    /// Returns what uses the variant `name`, as people are told, other variants
    /// called as `title` says.
    #[must_use]
    pub fn variant_uses<Name: Variant>(
        &self,
        name: &Name,
        title: impl Fn(&Name) -> String,
    ) -> VariantUses {
        let shown = Name::shown_in(self);
        let here: Vec<String> = name
            .scopes_in(&shown)
            .iter()
            .map(|scope| self.scope_title(scope, Name::choices(&shown)))
            .collect();
        let is_carried = self.carries(Name::PART);
        let of_settings = (is_carried && !name.scopes_in_settings(self).is_empty())
            .then(|| "the default settings".to_owned());
        let selected = self.selected_profile().map(|profile| &profile.name);
        let of_profiles = self
            .profiles
            .iter()
            .filter(|profile| Some(&profile.name) != selected)
            .filter(|profile| !name.scopes_in_profile(&profile.fields).is_empty())
            .map(|profile| format!("profile \"{}\"", profile.name));
        VariantUses {
            shown_by: here
                .into_iter()
                .chain(of_settings)
                .chain(of_profiles)
                .collect(),
            parent_of: Name::family(&shown)
                .children_of(name)
                .iter()
                .map(title)
                .collect(),
        }
    }

    /// Makes `edits` to the wallpapers shown, as [`Self::edit_look`] to the
    /// look.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    pub fn edit_wallpapers(&mut self, edits: Vec<ConfigEdit>) -> Result<Vec<ConfigEdit>, String> {
        if !self.keeps_changes_of(Part::Wallpaper) {
            return Ok(edits);
        }
        let mut fields = self.fields();
        let own = fields.wallpaper.as_deref().cloned().unwrap_or_default();
        fields.wallpaper = Some(Box::new(wallpaper_changes::apply(&own, &edits)?));
        self.set_fields(fields);
        Ok(Vec::new())
    }

    /// Makes `edits` to which interface variant shows where, as
    /// [`Self::edit_look`] to the look.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    pub fn edit_interface(&mut self, edits: Vec<ConfigEdit>) -> Result<Vec<ConfigEdit>, String> {
        if !self.keeps_changes_of(Part::Interface) {
            return Ok(edits);
        }
        let mut fields = self.fields();
        let own = fields.interface.as_deref().cloned().unwrap_or_default();
        fields.interface = Some(Box::new(interface_variant_changes::apply_to_shown(
            &own, &edits,
        )?));
        self.set_fields(fields);
        Ok(Vec::new())
    }

    /// Returns the selected profile's settings as they are to be written.
    ///
    /// Without a blank audio line, which would find any device, and with the
    /// look and wallpapers it shows now if it is in use and has its own.
    pub(super) fn fields_to_save(&self) -> ProfileFields {
        let mut fields = self.fields();
        fields.audio.retain(|pattern| !pattern.trim().is_empty());
        if self.edits_live() {
            let now = &self.settings_now;
            if fields.look.is_some() {
                fields.look = Some(now.current_look.clone());
            }
            if fields.wallpaper.is_some() {
                fields.wallpaper = Some(Box::new(now.current_wallpaper.clone()));
            }
            if fields.interface.is_some() {
                fields.interface = Some(Box::new(now.current_interface.clone()));
            }
        }
        fields
    }

    /// Returns what has been changed and not saved, each once.
    #[must_use]
    pub fn unsaved(&self) -> Vec<Unsaved> {
        let mut unsaved = Vec::new();
        if self.is_arranged() || self.is_live_layout_unsaved() {
            unsaved.push(Unsaved::Layout);
        }
        let to_save = self.fields_to_save();
        let written = self
            .selected_profile()
            .map(|profile| self.with_required_connections(profile.fields.clone()));
        let written = written.as_ref();
        let rest = |fields: &ProfileFields| ProfileFields {
            look: None,
            wallpaper: None,
            interface: None,
            ..fields.clone()
        };
        if written.is_some_and(|written| rest(written) != rest(&to_save)) {
            unsaved.push(Unsaved::Profile);
        }
        let now = &self.settings_now;
        if now.is_look_unsaved || written.is_some_and(|written| written.look != to_save.look) {
            unsaved.push(Unsaved::Style);
        }
        if now.style_variants.is_unsaved {
            unsaved.push(Unsaved::StyleVariants);
        }
        if now.is_wallpaper_unsaved
            || written.is_some_and(|written| written.wallpaper != to_save.wallpaper)
        {
            unsaved.push(Unsaved::Wallpaper);
        }
        if now.is_interface_unsaved
            || written.is_some_and(|written| written.interface != to_save.interface)
        {
            unsaved.push(Unsaved::Interface);
        }
        if now.interface_variants.is_unsaved {
            unsaved.push(Unsaved::InterfaceVariants);
        }
        if now.outline.is_unsaved {
            unsaved.push(Unsaved::Outline);
        }
        unsaved
    }

    /// Returns what saving writes.
    ///
    /// The selected profile, with its layout as the outputs are if it is in
    /// use, as arranged if it is not and that changed; and the settings, if
    /// they changed.
    #[must_use]
    pub fn save(&self) -> Saving {
        let edit = self.selected_profile().map(|profile| {
            let layout = match &self.profile_layout {
                None => ProfileLayout::AsTheOutputsAre,
                Some(shown) if self.is_arranged() => ProfileLayout::Given {
                    outputs: shown.layout_of(&self.arranged, &profile.layout),
                    copied_from: None,
                },
                Some(_) => ProfileLayout::Unchanged,
            };
            ProfileEdit::Save {
                name: profile.name.clone(),
                fields: Box::new(self.fields_to_save()),
                layout,
            }
        });
        Saving {
            edit,
            profile: self.is_profile_unsaved(),
            settings: self.settings_to_save(),
            has_changes: !self.unsaved().is_empty(),
        }
    }

    /// Returns whether the selected profile is changed and not saved: its
    /// layout, or what it says besides.
    fn is_profile_unsaved(&self) -> bool {
        self.selected_profile().is_some_and(|profile| {
            self.is_arranged()
                || self.is_live_layout_unsaved()
                || self.with_required_connections(profile.fields.clone()) != self.fields_to_save()
        })
    }

    /// Returns what of the settings is changed and not saved.
    const fn settings_to_save(&self) -> SavingSettings {
        let now = &self.settings_now;
        SavingSettings {
            defaults: now.is_look_unsaved
                || now.is_wallpaper_unsaved
                || now.is_interface_unsaved
                || now.outline.is_unsaved,
            style_variants: now.style_variants.is_unsaved,
            interface_variants: now.interface_variants.is_unsaved,
        }
    }

    /// Drops what has been changed and not saved, and returns what vaht is
    /// to drop or do again.
    pub fn revert(&mut self) -> Reverting {
        let unsaved = self.unsaved();
        let is_live_profile_changed = self.edits_live()
            && [Unsaved::Style, Unsaved::Wallpaper, Unsaved::Interface]
                .iter()
                .any(|part| unsaved.contains(part));
        let profile = self
            .selected_profile()
            .filter(|_| self.is_live_layout_unsaved())
            .map(|profile| profile.name.clone());
        self.draft = None;
        self.reset_arrangement();
        Reverting {
            settings: self.settings_to_save().has_any() || is_live_profile_changed,
            profile,
        }
    }
}
