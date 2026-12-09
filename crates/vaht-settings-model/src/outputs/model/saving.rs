//! What the window has changed and not saved, where a change of wallpaper
//! goes, and what saving and reverting do.

use vaht_ipc::{ConfigEdit, ProfileEdit, ProfileFields, ProfileLayout, Wallpapers};

use super::OutputsWindow;
use crate::outputs::wallpaper_changes;

/// The wallpapers vaht says there are.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct WallpapersNow {
    /// The wallpapers the outputs show now: the profile in use's, if it
    /// carries its own, else the settings'.
    current: Wallpapers,
    /// The settings' own, beneath the profile in use's.
    general: Wallpapers,
    /// Whether the settings' own are changed and not saved.
    has_general_changes: bool,
}

/// What has been changed and not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsaved {
    /// The layout: the outputs arranged and not applied, or a profile not in
    /// use set up otherwise.
    Layout,
    /// What the selected profile says besides its layout and wallpapers.
    Profile,
    /// The wallpapers: the settings' own, or the selected profile's.
    Wallpaper,
}

/// Where a change of wallpaper goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperTarget {
    /// Into the settings' own wallpapers, which every output profile without
    /// its own shows: at once, and into `settings.toml` when saved.
    Settings,
    /// Into the selected profile's own wallpapers: at once while it is in
    /// use, else kept by the window until the profile is saved.
    Profile,
}

/// Whether a profile has wallpapers of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnWallpaper {
    /// It has, starting as those shown.
    AsShown,
    /// It has none: the outputs show the settings'.
    None,
}

/// What saving writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Saving {
    /// The edit of the selected profile, if one is selected.
    pub edit: Option<ProfileEdit>,
    /// Whether the settings' changes are written into `settings.toml` too.
    pub settings: bool,
}

impl OutputsWindow {
    /// Follows vaht saying what the wallpapers are now (`current`), what the
    /// settings say beneath the profile in use's (`general`), and whether the
    /// settings' have changes not saved.
    pub fn read_wallpapers(
        &mut self,
        current: Wallpapers,
        general: Wallpapers,
        has_general_changes: bool,
    ) {
        self.wallpapers = WallpapersNow {
            current,
            general,
            has_general_changes,
        };
    }

    /// Returns where a change of wallpaper goes: into the selected profile if
    /// it has wallpapers of its own, else into the settings'.
    #[must_use]
    pub fn wallpaper_target(&self) -> WallpaperTarget {
        if self.selected_profile().is_some() && self.fields().wallpaper.is_some() {
            WallpaperTarget::Profile
        } else {
            WallpaperTarget::Settings
        }
    }

    /// Returns the wallpapers shown: the outputs' now, or what the profile not
    /// in use shown would give them.
    #[must_use]
    pub fn shown_wallpapers(&self) -> Wallpapers {
        if self.edits_live() {
            return self.wallpapers.current.clone();
        }
        self.fields()
            .wallpaper
            .map_or_else(|| self.wallpapers.general.clone(), |own| *own)
    }

    /// Gives the selected profile wallpapers of its own, starting as those
    /// shown, or takes them away (`OwnWallpaper::None`).
    pub fn set_own_wallpaper(&mut self, own: OwnWallpaper) {
        let mut fields = self.fields();
        fields.wallpaper = match own {
            OwnWallpaper::AsShown => Some(Box::new(self.shown_wallpapers())),
            OwnWallpaper::None => None,
        };
        self.set_fields(fields);
    }

    /// Makes `edits` to the wallpapers shown, and returns those for vaht to
    /// make: none when they are the profile not in use's, which the window
    /// keeps until it is saved.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    pub fn edit_wallpapers(&mut self, edits: Vec<ConfigEdit>) -> Result<Vec<ConfigEdit>, String> {
        if self.edits_live() || self.wallpaper_target() == WallpaperTarget::Settings {
            return Ok(edits);
        }
        let mut fields = self.fields();
        let own = fields.wallpaper.as_deref().cloned().unwrap_or_default();
        fields.wallpaper = Some(Box::new(wallpaper_changes::apply(&own, &edits)?));
        self.set_fields(fields);
        Ok(Vec::new())
    }

    /// Returns the selected profile's settings as they are to be written:
    /// without a blank audio line, which would find any device, and with the
    /// wallpapers it shows now if it is in use and has its own.
    pub(super) fn fields_to_save(&self) -> ProfileFields {
        let mut fields = self.fields();
        fields.audio.retain(|pattern| !pattern.trim().is_empty());
        if self.edits_live() && fields.wallpaper.is_some() {
            fields.wallpaper = Some(Box::new(self.wallpapers.current.clone()));
        }
        fields
    }

    /// Returns what has been changed and not saved, each once.
    #[must_use]
    pub fn unsaved(&self) -> Vec<Unsaved> {
        let mut unsaved = Vec::new();
        if self.is_arranged() {
            unsaved.push(Unsaved::Layout);
        }
        let to_save = self.fields_to_save();
        let written = self.selected_profile().map(|profile| &profile.fields);
        let without_wallpaper = |fields: &ProfileFields| ProfileFields {
            wallpaper: None,
            ..fields.clone()
        };
        if written.is_some_and(|written| without_wallpaper(written) != without_wallpaper(&to_save))
        {
            unsaved.push(Unsaved::Profile);
        }
        if self.wallpapers.has_general_changes
            || written.is_some_and(|written| written.wallpaper != to_save.wallpaper)
        {
            unsaved.push(Unsaved::Wallpaper);
        }
        unsaved
    }

    /// Returns what saving writes: the selected profile, with its layout as
    /// the outputs are if it is in use, as arranged if it is not and that
    /// changed; and the settings, if they changed.
    #[must_use]
    pub fn save(&self) -> Saving {
        let edit = self.selected_profile().map(|profile| {
            let layout = match &self.profile_layout {
                None => ProfileLayout::AsTheOutputsAre,
                Some(shown) if self.is_arranged() => {
                    ProfileLayout::Given(shown.layout_of(&self.arranged, &profile.layout))
                }
                Some(_) => ProfileLayout::Unchanged,
            };
            ProfileEdit::Save {
                name: profile.name.clone(),
                fields: self.fields_to_save(),
                layout,
            }
        });
        Saving {
            edit,
            settings: self.wallpapers.has_general_changes,
        }
    }

    /// Drops what has been changed and not saved, and returns whether vaht's
    /// changes of the settings are to be dropped too: the settings' own
    /// wallpapers, or those of the profile in use.
    pub fn revert(&mut self) -> bool {
        let is_live_profile_changed =
            self.edits_live() && self.unsaved().contains(&Unsaved::Wallpaper);
        self.draft = None;
        self.reset_arrangement();
        self.wallpapers.has_general_changes || is_live_profile_changed
    }
}
