//! Settings changed while vaht runs (`set-setting`, `set-style`), kept
//! apart from the files until `save-settings` writes them there (00 §3,
//! `SaveSettings`).
//!
//! A change is a key of `settings.toml` (`focus.model`, or
//! `input.device."My Mouse".accel_speed`) and a TOML value. It lasts across
//! reloads, so editing another file does not undo it; but if the user
//! edits the same setting in its file, the file wins and the change is
//! dropped.

use vaht_ipc::{ConfigPath, InterfaceSettings, Look, Wallpapers};

use super::{ConfigError, ConfigSource, SettingChange, Unsaid};

/// A change made, and what the file said at its key then.
#[derive(Debug, Clone, PartialEq)]
struct Override {
    /// The setting and the value it is changed to.
    change: SettingChange,
    /// What `settings.toml` said at the key when it was first changed.
    ///
    /// When the file says otherwise, the user changed it there, and the file
    /// wins.
    file_said: Option<toml::Value>,
}

/// What an output profile in use carries: a look, wallpapers, interface
/// settings, or some of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProfileSettings<'profile> {
    /// The profile's name.
    pub(crate) profile: &'profile str,
    /// The look, if it carries one.
    pub(crate) look: Option<&'profile Look>,
    /// The wallpapers, if it carries them.
    pub(crate) wallpaper: Option<&'profile Wallpapers>,
    /// The interface settings, if it carries them.
    pub(crate) interface: Option<&'profile InterfaceSettings>,
}

/// What the profile in use lays over the settings.
///
/// Its look, wallpapers and interface settings, whichever it carries, and the
/// changes of them made while it is in use, which leaving it drops.
#[derive(Debug, Clone, PartialEq)]
struct ProfileLayer {
    /// The profile's name.
    profile: String,
    /// The look it carries.
    look: Option<Look>,
    /// The wallpapers it carries.
    wallpaper: Option<Wallpapers>,
    /// The interface settings it carries.
    interface: Option<InterfaceSettings>,
    /// The changes made since, oldest first.
    changes: Vec<SettingChange>,
}

impl ProfileLayer {
    /// Returns the changes that lay what the profile carries over the
    /// settings, before any made since.
    fn carried_changes(&self) -> impl Iterator<Item = SettingChange> + '_ {
        let look = self.look.iter().flat_map(SettingChange::of_whole_look);
        let wallpaper = self.wallpaper.iter().map(SettingChange::of_whole_wallpaper);
        let interface = self
            .interface
            .iter()
            .flat_map(SettingChange::of_whole_interface);
        look.chain(wallpaper).chain(interface)
    }

    /// Returns every change the layer makes, in the order made.
    fn every_change(&self) -> impl Iterator<Item = SettingChange> + '_ {
        self.carried_changes().chain(self.changes.iter().cloned())
    }

    /// Returns this layer without the changes made since that put a key back
    /// to what the profile says.
    ///
    /// `file` is `settings.toml`'s.
    ///
    /// A key the profile leaves out is as `unsaid` has it.
    fn without_changes_back(&self, file: &toml::Table, unsaid: Unsaid<'_>) -> Self {
        let mut carried = file.clone();
        for change in self.carried_changes() {
            if let Err(message) = change.apply_to(&mut carried) {
                tracing::warn!(message, "what the profile carries cannot be laid");
                return self.clone();
            }
        }
        let mut changes = self.changes.clone();
        changes.retain(|made| !made.is_back_to(&carried, unsaid));
        Self {
            changes,
            ..self.clone()
        }
    }

    /// Returns whether `change` is of a part the profile carries, so lasts
    /// only while it is in use.
    fn takes(&self, change: &SettingChange) -> bool {
        (change.is_of_look() && self.look.is_some())
            || (change.is_of_wallpaper() && self.wallpaper.is_some())
            || (change.is_of_interface() && self.interface.is_some())
    }

    /// Returns what the profile carries.
    fn carried(&self) -> ProfileSettings<'_> {
        ProfileSettings {
            profile: &self.profile,
            look: self.look.as_ref(),
            wallpaper: self.wallpaper.as_ref(),
            interface: self.interface.as_ref(),
        }
    }
}

/// The settings changed in place, not (yet) in the files.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SettingOverrides {
    /// Each change, one per key, oldest first.
    changes: Vec<Override>,
    /// What the profile in use lays over them, if it carries a look,
    /// wallpapers or interface settings.
    layer: Option<ProfileLayer>,
}

impl SettingOverrides {
    /// Returns these changes with `change` made too, `file` being what
    /// `settings.toml` says now. A change that puts its key back to what the
    /// file said when it was first changed leaves no change.
    #[must_use]
    pub(crate) fn with(&self, change: SettingChange, file: &toml::Table) -> Self {
        let mut layer = self.layer.clone();
        // While a profile's look or wallpapers are in use, a change of them is
        // for as long.
        if let Some(layer) = layer.as_mut().filter(|layer| layer.takes(&change)) {
            layer
                .changes
                .retain(|made| !made.key.is_within(&change.key));
            layer.changes.push(change);
            return Self {
                changes: self.changes.clone(),
                layer: Some(layer.clone()),
            };
        }
        let mut changes = self.changes.clone();
        // A change of a table replaces the changes made inside it.
        changes.retain(|made| {
            made.change.key == change.key || !made.change.key.is_within(&change.key)
        });
        let file_said = match changes
            .iter()
            .position(|made| made.change.key == change.key)
        {
            Some(index) => changes.remove(index).file_said,
            None => change.read_from(file).cloned(),
        };
        // A change back to what the file says is no change.
        if change.value() != file_said {
            changes.push(Override { change, file_said });
        }
        Self { changes, layer }
    }

    /// Returns these without the changes that put a key back to what it was.
    ///
    /// What `settings.toml` (`file`) says, or the profile in use, and for a key
    /// either leaves out what `unsaid` has for it. Moving a titlebar button
    /// down and up again is no change.
    #[must_use]
    pub(crate) fn without_changes_back(&self, file: &toml::Table, unsaid: Unsaid<'_>) -> Self {
        let mut changes = self.changes.clone();
        changes.retain(|made| !made.change.is_back_to(file, unsaid));
        Self {
            changes,
            layer: self
                .layer
                .as_ref()
                .map(|layer| layer.without_changes_back(file, unsaid)),
        }
    }

    /// Lays what the profile in use carries over the settings, none if no
    /// profile in use carries anything. Returns whether that is not what was
    /// laid over them; changes made for another are dropped.
    pub(crate) fn follow_profile(&mut self, in_use: Option<ProfileSettings<'_>>) -> bool {
        let laid = self.layer.as_ref().map(ProfileLayer::carried);
        if laid == in_use {
            return false;
        }
        self.layer = in_use.map(|carried| ProfileLayer {
            profile: carried.profile.to_owned(),
            look: carried.look.cloned(),
            wallpaper: carried.wallpaper.cloned(),
            interface: carried.interface.cloned(),
            changes: Vec::new(),
        });
        true
    }

    /// Returns these without the changes made: the profile in use still lays
    /// what it carries over the files.
    #[must_use]
    pub(crate) fn reverted(&self) -> Self {
        Self {
            changes: Vec::new(),
            layer: self.layer.clone().map(|layer| ProfileLayer {
                changes: Vec::new(),
                ..layer
            }),
        }
    }

    /// Follows `settings.toml` read again as `file`.
    ///
    /// A change whose key the file now says otherwise than when it was made is
    /// dropped.
    pub(crate) fn follow_file(&mut self, file: &toml::Table) {
        self.changes.retain(|made| {
            let is_kept = made.change.read_from(file) == made.file_said.as_ref();
            if !is_kept {
                tracing::info!(
                    key = made.change.key(),
                    "a setting changed in place was edited in its file"
                );
            }
            is_kept
        });
    }

    /// Returns the key of each change, oldest first.
    pub(crate) fn keys(&self) -> Vec<ConfigPath> {
        self.changes
            .iter()
            .map(|made| made.change.key.clone())
            .collect()
    }

    /// Returns whether the settings are as the files say.
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.layer.is_none()
    }

    /// Returns whether the profile in use lays its own wallpapers over the
    /// settings'.
    pub(crate) fn lays_wallpaper(&self) -> bool {
        self.layer
            .as_ref()
            .is_some_and(|layer| layer.wallpaper.is_some())
    }

    /// Returns whether the profile in use lays a look of its own over the
    /// settings'.
    pub(crate) fn lays_look(&self) -> bool {
        self.layer
            .as_ref()
            .is_some_and(|layer| layer.look.is_some())
    }

    /// Makes the changes in `table`, `settings.toml`'s, without what the
    /// profile in use lays over them.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if a change cannot be made there.
    pub(crate) fn apply_changes_to(&self, table: &mut toml::Table) -> Result<(), String> {
        self.changes
            .iter()
            .try_for_each(|made| made.change.apply_to(table))
    }

    /// Returns whether anything is changed in place: of the settings, or of what
    /// the profile in use carries.
    pub(crate) fn has_any_changes(&self) -> bool {
        self.has_unsaved()
            || self
                .layer
                .as_ref()
                .is_some_and(|layer| !layer.changes.is_empty())
    }

    /// Returns whether there are changes `save` would write.
    pub(crate) fn has_unsaved(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Makes the changes in `table`, `settings.toml`'s.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if a change cannot be made there.
    pub(crate) fn apply_to(&self, table: &mut toml::Table) -> Result<(), String> {
        self.apply_changes_to(table)?;
        self.layer
            .iter()
            .flat_map(ProfileLayer::every_change)
            .try_for_each(|change| change.apply_to(table))
    }

    /// Writes the changes into the files `source` reads, and forgets them:
    /// the files say them now.
    ///
    /// # Errors
    ///
    /// Returns an error if a file cannot be read, parsed or written; the
    /// changes are kept.
    pub(crate) fn save(&mut self, source: &ConfigSource) -> Result<(), ConfigError> {
        source.write_settings(&self.written())?;
        self.changes.clear();
        Ok(())
    }

    /// Returns `settings.toml`'s text with the changes in it, as
    /// [`SettingOverrides::save`] writes it.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or parsed.
    pub(crate) fn text(&self, source: &ConfigSource) -> Result<String, ConfigError> {
        let (_, document) = source.document_with(&self.written())?;
        Ok(document.to_string())
    }

    /// Returns each change as the file is to say it: its key, and its value in
    /// TOML or none.
    fn written(&self) -> Vec<(&ConfigPath, Option<&str>)> {
        self.changes
            .iter()
            .map(|made| (&made.change.key, made.change.value.as_deref()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::config::Settings;

    /// The path of the dotted `key`.
    fn path(key: &str) -> ConfigPath {
        ConfigPath::parse(key).expect("each key named in these tests is a path")
    }

    /// The change `arguments` makes.
    fn change(arguments: &str) -> SettingChange {
        SettingChange::parse(arguments).unwrap_or_else(|error| {
            panic!("`{arguments}` is a well-formed change in the test: {error}")
        })
    }

    /// A `settings.toml` table.
    fn file(text: &str) -> toml::Table {
        toml::from_str(text).expect("valid TOML")
    }

    #[rstest]
    #[case::bare_word("focus.model sloppy", "focus.model \"sloppy\"")]
    #[case::toml_value("taskbar.auto_hide true", "taskbar.auto_hide true")]
    #[case::number(
        "focus.auto_raise_delay_milliseconds 300",
        "focus.auto_raise_delay_milliseconds 300"
    )]
    #[case::quoted_part(
        "input.device.\"My Mouse\".accel_speed 0.5",
        "input.device.\"My Mouse\".accel_speed 0.5"
    )]
    fn a_change_writes_what_it_reads(#[case] arguments: &str, #[case] written: &str) {
        assert_eq!(change(arguments).to_string(), written);
    }

    #[rstest]
    #[case::no_value("focus.model", "needs a key")]
    #[case::no_key("", "needs a key")]
    #[case::unknown_key("focus.modle sloppy", "unknown field")]
    #[case::wrong_type("taskbar.auto_hide maybe", "invalid type")]
    #[case::a_string_as_a_table("style.name x", "expected a string")]
    fn a_change_settings_cannot_hold_is_refused(#[case] arguments: &str, #[case] expected: &str) {
        let error = SettingChange::parse(arguments).expect_err(arguments);
        assert!(error.contains(expected), "{error}");
    }

    #[test]
    fn a_change_of_look_while_a_profile_carries_one_lasts_only_that_long() {
        let own = file("style = \"mine\"\n");
        let look = Look {
            style: Some("red".to_owned()),
            ..Look::default()
        };
        let mut overrides = SettingOverrides::default();
        assert!(overrides.follow_profile(Some(ProfileSettings {
            profile: "tv",
            look: Some(&look),
            wallpaper: None,
            interface: None,
        })));
        let mut changed = overrides.with(change("style blue"), &own);
        assert!(!changed.has_unsaved(), "nothing for save-settings to write");
        let mut applied = own.clone();
        changed
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        assert_eq!(applied["style"].as_str(), Some("blue"));
        assert!(changed.follow_profile(None), "the profile is left");
        let mut applied = own.clone();
        changed
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        assert_eq!(applied["style"].as_str(), Some("mine"));
    }

    #[test]
    fn a_style_option_put_back_to_the_default_the_profile_writes_out_is_no_change() {
        let bare = file("");
        let built_in = Settings::built_in_table();
        // The default style, which is built in, and its own default shading.
        let unsaid = Unsaid::new(&built_in, std::path::Path::new("/nonexistent"));
        let look: Look = toml::from_str("style_options = { shading = \"deep\" }").expect("a look");
        let mut carrying = SettingOverrides::default();
        assert!(carrying.follow_profile(Some(ProfileSettings {
            profile: "office",
            look: Some(&look),
            wallpaper: None,
            interface: None,
        })));
        let soft = carrying
            .with(change("style_options.shading soft"), &bare)
            .without_changes_back(&bare, unsaid);
        assert_ne!(soft, carrying);
        // The window takes the choice out, the default being what it is.
        for back in [&["style_options", "shading"][..], &["style_options"]] {
            let unset = SettingChange::unset(path(&back.join(".")));
            assert_eq!(
                soft.with(unset, &bare).without_changes_back(&bare, unsaid),
                carrying,
                "{back:?}"
            );
        }
    }

    #[test]
    fn an_outputs_option_left_to_match_is_a_change_though_it_said_the_styles_default() {
        let built_in = Settings::built_in_table();
        let unsaid = Unsaid::new(&built_in, std::path::Path::new("/nonexistent"));
        let own = file(
            "style_options = { shading = \"soft\" }\n\
             [outputs.DP-2]\nstyle_options = { shading = \"deep\" }\n",
        );
        let matching = SettingChange::unset(path("outputs.DP-2.style_options.shading"));
        let changed = SettingOverrides::default()
            .with(matching, &own)
            .without_changes_back(&own, unsaid);
        assert!(!changed.is_empty(), "it is soft now, as every output's");
    }

    #[test]
    fn a_change_back_to_what_the_profile_in_use_says_leaves_no_change() {
        let bare = file("");
        let built_in = Settings::built_in_table();
        let unsaid = Unsaid::new(&built_in, std::path::Path::new("/nonexistent"));
        let interface = InterfaceSettings::of(&serde_json::json!({ "taskbar": { "edge": "top" } }));
        let mut carrying = SettingOverrides::default();
        assert!(carrying.follow_profile(Some(ProfileSettings {
            profile: "tv",
            look: None,
            wallpaper: None,
            interface: Some(&interface),
        })));
        let made = |overrides: &SettingOverrides, text: &str| {
            overrides
                .with(change(text), &bare)
                .without_changes_back(&bare, unsaid)
        };
        let moved = made(&carrying, "taskbar.edge bottom");
        assert_ne!(moved, carrying);
        assert_eq!(
            made(&moved, "taskbar.edge top"),
            carrying,
            "back to what the profile says"
        );
        // A key the profile leaves out is vaht's own.
        let hidden = made(&carrying, "taskbar.auto_hide true");
        assert_ne!(hidden, carrying);
        assert_eq!(
            made(&hidden, "taskbar.auto_hide false"),
            carrying,
            "back to vaht's own"
        );
    }

    #[test]
    fn a_change_outlasts_reloads_until_its_file_says_otherwise() {
        let original = file("[focus]\nmodel = \"click\"\n");
        let overrides = SettingOverrides::default()
            .with(change("focus.model sloppy"), &original)
            .with(change("style one"), &original);
        let mut table = original.clone();
        overrides
            .apply_to(&mut table)
            .expect("the test's change suits the settings");
        let settings = Settings::from_table(table).expect("the test's input is well-formed");
        assert_eq!(settings.style.as_deref(), Some("one"));

        let mut followed = overrides.clone();
        followed.follow_file(&file(
            "[focus]\nmodel = \"click\"\n[taskbar]\nauto_hide = true\n",
        ));
        assert_eq!(followed, overrides, "another setting edited");
        followed.follow_file(&file("style = \"two\"\n[focus]\nmodel = \"click\"\n"));
        assert_eq!(
            followed,
            SettingOverrides::default().with(change("focus.model sloppy"), &original),
            "the file wins"
        );
    }

    #[test]
    fn changing_a_key_again_keeps_what_the_file_first_said() {
        let original = file("");
        let overrides = SettingOverrides::default()
            .with(change("focus.model sloppy"), &original)
            .with(
                change("focus.model click"),
                &file("[focus]\nmodel = \"x\"\n"),
            );
        let mut followed = overrides.clone();
        followed.follow_file(&original);
        assert_eq!(followed, overrides);
        assert!(!followed.is_empty());
    }

    #[test]
    fn changing_a_key_back_to_what_its_file_says_leaves_no_change() {
        let original = file("[focus]\nmodel = \"click\"\n");
        let changed = SettingOverrides::default().with(change("focus.model sloppy"), &original);
        assert!(!changed.is_empty());
        let back = changed.with(change("focus.model click"), &original);
        assert!(back.is_empty(), "set back to the file's value");
        // A key the file leaves out is back when it is unset.
        let bare = file("");
        let set = SettingOverrides::default().with(change("focus.model sloppy"), &bare);
        let unset = set.with(SettingChange::unset(path("focus.model")), &bare);
        assert!(unset.is_empty(), "unset where the file has none");
        // Changing it to what the file says at once is no change either.
        assert!(
            SettingOverrides::default()
                .with(change("focus.model click"), &original)
                .is_empty()
        );
    }

    #[test]
    fn changing_a_key_the_file_leaves_out_back_to_what_vaht_has_built_in_leaves_no_change() {
        let built_in = file("[focus]\nmodel = \"click\"\n");
        let bare = file("");
        let unsaid = Unsaid::new(&built_in, std::path::Path::new("/nonexistent"));
        let changed = SettingOverrides::default()
            .with(change("focus.model sloppy"), &bare)
            .without_changes_back(&bare, unsaid);
        assert!(!changed.is_empty());
        let back = changed
            .with(change("focus.model click"), &bare)
            .without_changes_back(&bare, unsaid);
        assert!(back.is_empty(), "back to vaht's own");
        // A file that says otherwise is what a change goes back to.
        let own = file("[focus]\nmodel = \"sloppy\"\n");
        let to_built_in = SettingOverrides::default()
            .with(change("focus.model click"), &own)
            .without_changes_back(&own, unsaid);
        assert!(!to_built_in.is_empty(), "the file says sloppy");
    }

    #[test]
    fn changing_a_table_replaces_the_changes_inside_it() {
        let original = file("");
        let inside = |key: &str, value: &str| {
            SettingChange::set(
                path(&format!("style_options.{key}")),
                &toml::Value::String(value.to_owned()),
            )
        };
        let changed = SettingOverrides::default()
            .with(inside("palette", "blue"), &original)
            .with(inside("shading", "soft"), &original);
        assert_eq!(changed.keys().len(), 2);
        // Putting the whole table back to the default, which the file has none
        // of, leaves nothing changed.
        let reset = changed.with(SettingChange::unset(path("style_options")), &original);
        assert!(reset.is_empty());
        // Where the file has the table, the table's removal is the change.
        let saved = file("[style_options]\npalette = \"red\"\n");
        let reset = SettingOverrides::default()
            .with(inside("palette", "blue"), &saved)
            .with(SettingChange::unset(path("style_options")), &saved);
        assert_eq!(reset.keys(), [path("style_options")]);
    }

    #[test]
    fn a_profile_carrying_only_one_part_leaves_changes_of_the_other_to_be_saved() {
        let own = file("");
        let wallpapers: Wallpapers =
            toml::from_str("image = \"tv.png\"\n").expect("the test's TOML is well-formed");
        let mut overrides = SettingOverrides::default();
        overrides.follow_profile(Some(ProfileSettings {
            profile: "tv",
            look: None,
            wallpaper: Some(&wallpapers),
            interface: None,
        }));
        let image = |text: &str| change(&format!("wallpaper.image {text}"));
        let changed = overrides
            .with(image("\"mine.png\""), &own)
            .with(change("style blue"), &own);
        assert_eq!(
            changed.keys(),
            [path("style")],
            "the style is the file's to save; the wallpaper lasts with the profile"
        );
        let mut applied = own.clone();
        changed
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        assert_eq!(applied["wallpaper"]["image"].as_str(), Some("mine.png"));
        let mut left = changed;
        assert!(left.follow_profile(None));
        let mut applied = own.clone();
        left.apply_to(&mut applied)
            .expect("the test's change suits the settings");
        assert!(applied.get("wallpaper").is_none(), "gone with the profile");
    }

    #[test]
    fn a_profiles_interface_settings_of_outputs_and_workspaces_replace_the_settings_own() {
        let own = file("[interface.workspaces.2.taskbar]\nauto_hide = true\n");
        let interface: InterfaceSettings =
            toml::from_str("[outputs.DP-2.taskbar]\nedge = \"top\"\n")
                .expect("the test's TOML is well-formed");
        let mut overrides = SettingOverrides::default();
        overrides.follow_profile(Some(ProfileSettings {
            profile: "tv",
            look: None,
            wallpaper: None,
            interface: Some(&interface),
        }));
        let mut applied = own.clone();
        overrides
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        let settings = Settings::from_table(applied).expect("the test's input is well-formed");
        let two = "2".parse().ok();
        assert_eq!(
            settings.taskbar_on("DP-2", None).edge,
            crate::config::TaskbarEdge::Top
        );
        assert!(
            !settings.taskbar_on("HDMI-1", two).auto_hide,
            "the settings' workspace 2 is not the profile's"
        );
        assert!(overrides.follow_profile(None));
        let mut applied = own.clone();
        overrides
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        let settings = Settings::from_table(applied).expect("the test's input is well-formed");
        assert!(
            settings.taskbar_on("HDMI-1", two).auto_hide,
            "the file's again"
        );
    }

    #[test]
    fn a_profiles_interface_settings_replace_all_of_the_settings_while_it_is_in_use() {
        let own = file("[taskbar]\nauto_hide = true\nedge = \"bottom\"\n");
        let interface: InterfaceSettings =
            toml::from_str("[taskbar]\nedge = \"top\"\n").expect("the test's TOML is well-formed");
        let mut overrides = SettingOverrides::default();
        assert!(overrides.follow_profile(Some(ProfileSettings {
            profile: "tv",
            look: None,
            wallpaper: None,
            interface: Some(&interface),
        })));
        let changed = overrides
            .with(change("menus.icons false"), &own)
            .with(change("focus.model sloppy"), &own);
        assert_eq!(
            changed.keys(),
            [path("focus.model")],
            "the interface setting lasts with the profile; the other is the file's"
        );
        let mut applied = own.clone();
        changed
            .apply_to(&mut applied)
            .expect("the test's change suits the settings");
        let settings = Settings::from_table(applied).expect("the test's input is well-formed");
        assert_eq!(
            (
                settings.taskbar.edge,
                settings.taskbar.auto_hide,
                settings.menus.icons
            ),
            (crate::config::TaskbarEdge::Top, false, false),
            "the profile's, the rest at their defaults, and the change"
        );
        let mut left = changed;
        assert!(left.follow_profile(None));
        let mut applied = own.clone();
        left.apply_to(&mut applied)
            .expect("the test's change suits the settings");
        let settings = Settings::from_table(applied).expect("the test's input is well-formed");
        assert_eq!(
            (
                settings.taskbar.edge,
                settings.taskbar.auto_hide,
                settings.menus.icons
            ),
            (crate::config::TaskbarEdge::Bottom, true, true),
            "the file's again"
        );
    }
}
