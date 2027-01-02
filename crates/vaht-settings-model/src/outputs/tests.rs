use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use vaht_ipc::{
    ConfigEdit, Look, ModeDescription, OutputDescription, OutputTransform, ProfileDescription,
    ProfileEdit, ProfileFields, ProfileLayout, ProfileOutput, Wallpapers, WantedMode,
};

use super::*;

/// The mode every output here has.
const MODE: ModeDescription = ModeDescription {
    width: 1920,
    height: 1080,
    refresh_millihertz: 60_000,
};

/// Returns a 1920 by 1080 output on `connector` at `x`.
fn output(connector: &str, x: i32, is_primary: bool) -> OutputDescription {
    OutputDescription {
        connector: connector.to_owned(),
        make: String::new(),
        model: String::new(),
        serial: String::new(),
        is_enabled: true,
        is_primary,
        mode: Some(MODE),
        modes: vec![MODE],
        preferred_mode: Some(MODE),
        position: [x, 0],
        scale: 1.0,
        transform: OutputTransform::Normal,
        vrr: vaht_ipc::Vrr::default(),
        hdr: false,
        is_scanned_out: false,
    }
}

/// Two outputs side by side.
fn pair() -> Arrangement {
    Arrangement::of(&[output("A", 0, true), output("B", 1920, false)])
}

/// Returns each output's position.
fn positions(arrangement: &Arrangement) -> Vec<[i32; 2]> {
    arrangement
        .outputs()
        .iter()
        .map(|output| output.setup.position)
        .collect()
}

#[test]
fn a_dragged_output_goes_against_the_nearest_side_lined_up_when_close() {
    let mut arrangement = pair();
    arrangement.move_to("B", [-1900, 30]);
    assert_eq!(positions(&arrangement), [[1920, 0], [0, 0]], "left of A");
    let mut arrangement = pair();
    arrangement.move_to("B", [300, 1000]);
    assert_eq!(positions(&arrangement), [[0, 0], [300, 1080]], "below A");
    let mut arrangement = pair();
    arrangement.move_to("B", [3000, 400]);
    assert_eq!(
        positions(&arrangement),
        [[0, 0], [1920, 400]],
        "not left floating"
    );
}

#[test]
fn an_output_that_changes_size_leaves_no_gap_and_no_overlap() {
    let mut arrangement = pair();
    arrangement.set_scale("A", 2.0);
    assert_eq!(positions(&arrangement), [[0, 0], [960, 0]]);
    arrangement.set_scale("A", 1.0);
    arrangement.set_transform("A", OutputTransform::Turned90);
    assert_eq!(positions(&arrangement), [[0, 0], [1080, 0]]);
}

#[test]
fn an_output_that_grows_keeps_the_others_on_the_side_they_were() {
    let four_k = ModeDescription {
        width: 3840,
        height: 2160,
        refresh_millihertz: 60_000,
    };
    let mut arrangement = pair();
    arrangement.set_mode("A", four_k);
    assert_eq!(
        positions(&arrangement),
        [[0, 0], [3840, 0]],
        "still right of A"
    );
    arrangement.set_mode("A", MODE);
    assert_eq!(positions(&arrangement), [[0, 0], [1920, 0]]);
    let mut arrangement = pair();
    arrangement.move_to("B", [0, 1080]);
    arrangement.set_mode("A", four_k);
    assert_eq!(
        positions(&arrangement),
        [[0, 0], [0, 2160]],
        "still below A"
    );
}

#[test]
fn turning_an_output_off_moves_the_primary_place_and_the_last_stays_on() {
    let mut arrangement = pair();
    arrangement.set_enabled("A", false);
    let right = arrangement
        .output("B")
        .expect("the test's arrangement has the output");
    assert!(right.setup.is_primary);
    assert_eq!(right.setup.position, [0, 0]);
    arrangement.set_enabled("B", false);
    assert!(
        arrangement
            .output("B")
            .expect("the test's arrangement has the output")
            .setup
            .is_enabled
    );
    arrangement.set_enabled("A", true);
    assert_eq!(positions(&arrangement), [[1920, 0], [0, 0]]);
}

/// Returns a profile, its outputs here unless `missing` names one.
fn profile(name: &str, is_applied: bool, missing: &[&str]) -> ProfileDescription {
    ProfileDescription {
        name: name.to_owned(),
        fields: ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            by_connector: BTreeSet::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        },
        missing: missing.iter().map(|&output| output.to_owned()).collect(),
        is_applied,
        layout: layout(&[("A", 0), ("B", 1920)], missing),
    }
}

/// Returns a profile's layout: the connected outputs `on` at their x, then
/// `missing`, not connected, to their right.
fn layout(on: &[(&str, i32)], missing: &[&str]) -> Vec<ProfileOutput> {
    let output = |entry: usize, label: &str, connector: Option<&str>, x: i32| ProfileOutput {
        entry: Some(entry),
        label: label.to_owned(),
        table: label.to_owned(),
        connector: connector.map(str::to_owned),
        is_enabled: true,
        mode: None,
        position: Some([x, 0]),
        scale: 1.0,
        transform: OutputTransform::Normal,
        is_primary: entry == 0,
    };
    let connected = on
        .iter()
        .enumerate()
        .map(|(entry, &(name, x))| output(entry, name, Some(name), x));
    let gone = missing.iter().enumerate().map(|(index, &name)| {
        let entry = on.len() + index;
        let x = 1920 * i32::try_from(entry).expect("the test's numbers fit the type");
        output(entry, name, None, x)
    });
    connected.chain(gone).collect()
}

/// Returns a window told of `office` (applied), `single` and `away`.
fn window() -> OutputsWindow {
    let mut outputs = OutputsWindow::default();
    outputs.read_outputs(&[output("A", 0, true), output("B", 1920, false)]);
    outputs.read_profiles(vec![
        profile("office", true, &[]),
        profile("single", false, &[]),
        profile("away", false, &["C"]),
    ]);
    outputs
}

/// Returns the selected profile's name.
fn selected(outputs: &OutputsWindow) -> Option<&str> {
    outputs
        .selected_profile()
        .map(|profile| profile.name.as_str())
}

#[test]
fn the_applied_profile_is_selected_and_only_one_that_fits_can_be_applied() {
    let mut outputs = window();
    assert_eq!(selected(&outputs), Some("office"));
    assert_eq!(outputs.applicable(), None, "applied already");
    outputs.select("single");
    assert_eq!(selected(&outputs), Some("single"), "selected, not applied");
    assert_eq!(outputs.applicable(), Some("single"));
    outputs.select("away");
    assert_eq!(outputs.applicable(), None, "C is not connected");
    // The cycle key applied another: the selection follows.
    outputs.read_profiles(vec![
        profile("office", false, &[]),
        profile("single", true, &[]),
        profile("away", false, &["C"]),
    ]);
    assert_eq!(selected(&outputs), Some("single"));
}

/// Returns the layout `saving` gives the profile it saves.
fn saved_layout(saving: Saving) -> ProfileLayout {
    match saving.edit {
        Some(ProfileEdit::Save { layout, .. }) => layout,
        other => panic!("a save: {other:?}"),
    }
}

#[test]
fn the_profile_in_use_saves_the_outputs_as_they_are_and_another_its_own_layout() {
    let mut outputs = window();
    assert!(outputs.edits_live());
    assert_eq!(saved_layout(outputs.save()), ProfileLayout::AsTheOutputsAre);
    outputs.select("single");
    assert!(!outputs.edits_live(), "single is not in use");
    assert_eq!(
        saved_layout(outputs.save()),
        ProfileLayout::Unchanged,
        "nothing of its layout changed"
    );
    outputs.arrangement_mut().set_scale("B", 2.0);
    assert_eq!(outputs.unsaved(), [Unsaved::Layout]);
    let ProfileLayout::Given { outputs: given, .. } = saved_layout(outputs.save()) else {
        panic!("a layout given");
    };
    assert_eq!(given.len(), 2);
    assert_eq!(given[1].scale, 2.0);
    assert_eq!(
        (given[0].mode, given[0].position),
        (None, Some([0, 0])),
        "what was left to vaht, or said, stays so"
    );
    outputs.select_live();
    assert!(outputs.edits_live());
    assert_eq!(outputs.save().edit, None, "no profile to save");
}

#[test]
fn a_profile_not_in_use_shows_its_own_layout_with_its_outputs_not_connected() {
    let mut outputs = window();
    let mut away = profile("away", false, &["Dell U2720Q"]);
    away.layout[2].mode = Some(AWAY_MODE);
    away.layout[1].is_enabled = false;
    outputs.read_profiles(vec![profile("office", true, &[]), away]);
    outputs.select("away");
    let arrangement = outputs.arrangement();
    let names: Vec<&str> = arrangement
        .outputs()
        .iter()
        .map(ArrangedOutput::connector)
        .collect();
    assert_eq!(names, ["A", "B", "Dell U2720Q"]);
    assert!(
        !arrangement
            .output("B")
            .expect("the test's arrangement has the output")
            .setup
            .is_enabled
    );
    let dell = arrangement.output("Dell U2720Q").expect("the stand-in");
    assert_eq!(
        dell.setup.mode,
        Some(ModeDescription {
            width: 2560,
            height: 1440,
            refresh_millihertz: 59_951,
        }),
        "the mode the profile says"
    );
    assert_eq!(dell.setup.position, [3840, 0]);
    assert!(outputs.is_missing("Dell U2720Q") && !outputs.is_missing("A"));
    assert!(!outputs.is_arranged());
    outputs.arrangement_mut().set_scale("Dell U2720Q", 2.0);
    let ProfileLayout::Given { outputs: given, .. } = saved_layout(outputs.save()) else {
        panic!("a layout given");
    };
    assert_eq!(
        (given[2].connector.as_deref(), given[2].mode, given[2].scale),
        (None, Some(AWAY_MODE), 2.0),
        "still not connected, its mode as written"
    );
}

/// The mode the profile `away` gives its output not connected.
const AWAY_MODE: WantedMode = WantedMode {
    width: 2560,
    height: 1440,
    refresh_millihertz: Some(59_951),
};

/// Returns the wallpapers with `image` for every output.
fn wallpapers(image: &str) -> Wallpapers {
    serde_json::from_value(serde_json::json!({ "image": image }))
        .expect("the test's JSON has the type's shape")
}

/// Returns what vaht says when the outputs show `current` wallpapers, the
/// settings' own being `general`, and whether those are changed.
fn showing(current: &str, general: &str, is_wallpaper_unsaved: bool) -> SettingsNow {
    SettingsNow {
        current_wallpaper: wallpapers(current),
        general_wallpaper: wallpapers(general),
        is_wallpaper_unsaved,
        ..SettingsNow::default()
    }
}

/// Returns the edit that sets every output's image to `image`.
fn image_edit(image: &str) -> ConfigEdit {
    ConfigEdit::Set {
        path: vaht_ipc::ConfigPath::parse("wallpaper.image")
            .expect("the test's key is well-formed"),
        value: serde_json::json!(image),
    }
}

#[test]
fn a_wallpaper_change_goes_into_a_profile_with_its_own_and_else_to_the_settings() {
    let mut outputs = window();
    outputs.read_settings(showing("now.png", "now.png", false));
    outputs.select("single");
    assert_eq!(
        outputs.change_target(Part::Wallpaper),
        ChangeTarget::Settings
    );
    assert_eq!(outputs.shown_wallpapers(), wallpapers("now.png"));
    assert_eq!(
        outputs.edit_wallpapers(vec![image_edit("all.png")]),
        Ok(vec![image_edit("all.png")]),
        "for vaht: the settings' own"
    );
    outputs.read_settings(showing("all.png", "all.png", true));
    let saving = outputs.save();
    assert_eq!(
        (saving.profile, saving.settings.defaults),
        (false, true),
        "the defaults alone to save"
    );
    let mut fields = outputs.fields();
    fields.wallpaper = Some(Box::new(wallpapers("tv.png")));
    outputs.set_fields(fields);
    assert_eq!(
        outputs.change_target(Part::Wallpaper),
        ChangeTarget::Profile
    );
    assert_eq!(outputs.shown_wallpapers(), wallpapers("tv.png"));
    assert_eq!(
        outputs.edit_wallpapers(vec![image_edit("couch.png")]),
        Ok(Vec::new()),
        "kept by the window"
    );
    assert_eq!(outputs.shown_wallpapers(), wallpapers("couch.png"));
    assert_eq!(outputs.unsaved(), [Unsaved::Wallpaper]);
    let saving = outputs.save();
    assert!(saving.profile, "the profile to save too");
    let Some(ProfileEdit::Save { fields, .. }) = saving.edit else {
        panic!("a save");
    };
    assert_eq!(fields.wallpaper.as_deref(), Some(&wallpapers("couch.png")));
}

#[test]
fn the_profile_in_use_saves_the_wallpapers_it_shows_and_reverting_drops_them() {
    let mut outputs = window();
    let mut office = profile("office", true, &[]);
    office.fields.wallpaper = Some(Box::new(wallpapers("desk.png")));
    outputs.read_profiles(vec![office]);
    outputs.read_settings(showing("desk.png", "all.png", false));
    assert_eq!(
        outputs.change_target(Part::Wallpaper),
        ChangeTarget::Profile
    );
    assert_eq!(
        outputs.edit_wallpapers(vec![image_edit("new.png")]),
        Ok(vec![image_edit("new.png")]),
        "in use: vaht changes it at once"
    );
    outputs.read_settings(showing("new.png", "all.png", false));
    assert_eq!(outputs.unsaved(), [Unsaved::Wallpaper]);
    let saving = outputs.save();
    assert!(!saving.settings.defaults);
    let Some(ProfileEdit::Save { fields, .. }) = saving.edit else {
        panic!("a save");
    };
    assert_eq!(fields.wallpaper.as_deref(), Some(&wallpapers("new.png")));
    assert!(outputs.revert().settings, "vaht drops the change");
    outputs.read_settings(showing("desk.png", "all.png", true));
    assert_eq!(outputs.unsaved(), [Unsaved::Wallpaper]);
    assert!(
        outputs.save().settings.defaults,
        "the settings' own changed"
    );
}

#[test]
fn a_change_sent_is_shown_where_vaht_will_make_it() {
    let mut outputs = window();
    outputs.read_settings(showing("all.png", "all.png", false));
    outputs.settings_sent(vec![image_edit("new.png")]);
    assert_eq!(outputs.shown_wallpapers(), wallpapers("new.png"));
    assert!(
        outputs.save().settings.defaults,
        "the settings' own changed"
    );

    let mut office = profile("office", true, &[]);
    office.fields.wallpaper = Some(Box::new(wallpapers("desk.png")));
    let mut outputs = window();
    outputs.read_profiles(vec![office, profile("single", false, &[])]);
    outputs.read_settings(showing("desk.png", "all.png", false));
    outputs.settings_sent(vec![image_edit("new.png")]);
    assert_eq!(outputs.shown_wallpapers(), wallpapers("new.png"));
    assert!(
        !outputs.save().settings.defaults,
        "the profile in use's own changed"
    );
    outputs.select("single");
    assert_eq!(outputs.shown_wallpapers(), wallpapers("all.png"));
}

#[test]
fn a_profile_given_its_own_wallpapers_starts_with_those_shown() {
    let mut outputs = window();
    outputs.read_settings(showing("all.png", "all.png", false));
    outputs.select("single");
    assert_eq!(
        outputs.change_target(Part::Wallpaper),
        ChangeTarget::Settings
    );
    outputs.set_carried(Part::Wallpaper, Carry::AsShown);
    assert_eq!(
        outputs.change_target(Part::Wallpaper),
        ChangeTarget::Profile
    );
    assert_eq!(
        outputs.fields().wallpaper.as_deref(),
        Some(&wallpapers("all.png"))
    );
    assert_eq!(outputs.unsaved(), [Unsaved::Wallpaper]);
    outputs.set_carried(Part::Wallpaper, Carry::None);
    assert_eq!(outputs.unsaved(), []);
}

/// Returns a look of `style`.
fn look_of(style: &str) -> Look {
    Look {
        style: Some(style.to_owned()),
        ..Look::default()
    }
}

#[test]
fn a_style_change_goes_into_a_profile_with_its_own_and_one_not_in_use_keeps_it() {
    let mut outputs = window();
    outputs.read_settings(SettingsNow {
        current_look: look_of("dark"),
        general_look: look_of("dark"),
        ..SettingsNow::default()
    });
    let style_edit = |style: &str| {
        look_changes::assigning(
            &Look::default(),
            &vaht_ipc::Scope::default(),
            Some(&vaht_ipc::StyleVariantName::built_in(style)),
        )
    };
    outputs.select("single");
    assert_eq!(outputs.change_target(Part::Style), ChangeTarget::Settings);
    assert_eq!(
        outputs.edit_look(style_edit("light")),
        Ok(style_edit("light")),
        "for vaht: the settings' own"
    );
    outputs.set_carried(Part::Style, Carry::AsShown);
    assert_eq!(outputs.change_target(Part::Style), ChangeTarget::Profile);
    assert_eq!(outputs.shown_look(), look_of("dark"));
    assert_eq!(outputs.edit_look(style_edit("light")), Ok(Vec::new()));
    assert_eq!(outputs.shown_look(), look_of("light"));
    assert_eq!(outputs.unsaved(), [Unsaved::Style]);
    let Some(ProfileEdit::Save { fields, .. }) = outputs.save().edit else {
        panic!("a save");
    };
    assert_eq!(fields.look, Some(look_of("light")));
    outputs.set_carried(Part::Style, Carry::None);
    assert_eq!(outputs.unsaved(), []);
}

#[test]
fn the_profile_in_use_saves_the_style_it_shows() {
    let mut outputs = window();
    let mut office = profile("office", true, &[]);
    office.fields.look = Some(look_of("dark"));
    outputs.read_profiles(vec![office]);
    outputs.read_settings(SettingsNow {
        current_look: look_of("light"),
        general_look: look_of("plain"),
        ..SettingsNow::default()
    });
    assert_eq!(outputs.shown_look(), look_of("light"), "as vaht says");
    assert_eq!(outputs.unsaved(), [Unsaved::Style]);
    let Some(ProfileEdit::Save { fields, .. }) = outputs.save().edit else {
        panic!("a save");
    };
    assert_eq!(fields.look, Some(look_of("light")));
    assert!(outputs.revert().settings, "vaht drops the change");
}

#[test]
fn reverting_drops_a_profiles_changes_kept_by_the_window() {
    let mut outputs = window();
    outputs.select("single");
    outputs.arrangement_mut().set_scale("B", 2.0);
    let mut fields = outputs.fields();
    fields.audio = vec!["bluez".to_owned()];
    outputs.set_fields(fields);
    assert_eq!(outputs.unsaved(), [Unsaved::Layout, Unsaved::Profile]);
    assert_eq!(
        outputs.revert(),
        Reverting {
            settings: false,
            profile: None
        },
        "nothing of vaht's to drop or do"
    );
    assert_eq!(outputs.unsaved(), []);
}

#[test]
fn an_arrangement_being_made_survives_news_that_changes_nothing() {
    let mut outputs = window();
    outputs.arrangement_mut().set_scale("A", 2.0);
    let mut scanned_out = output("A", 0, true);
    scanned_out.is_scanned_out = true;
    outputs.read_outputs(&[scanned_out, output("B", 1920, false)]);
    assert!(outputs.is_arranged());
    outputs.read_outputs(&[output("A", 0, true)]);
    assert!(!outputs.is_arranged(), "an output went");
}

#[test]
fn profiles_move_within_the_list_and_take_only_free_names() {
    let mut outputs = window();
    assert_eq!(
        outputs.move_selected(CycleStep::Earlier),
        None,
        "already first"
    );
    assert_eq!(
        outputs.move_selected(CycleStep::Later),
        Some(ProfileEdit::Move {
            name: "office".to_owned(),
            index: 1
        })
    );
    assert_eq!(outputs.rename("single"), None);
    assert_eq!(outputs.save_new("  ", NewSettings::Default), None);
    assert!(outputs.rename("desk").is_some());
    assert_eq!(selected(&outputs), Some("desk"));
}

#[test]
fn a_new_profile_starts_with_default_settings_or_a_copy_of_those_shown() {
    let mut outputs = window();
    outputs.set_fields(ProfileFields {
        computers: None,
        is_cycled: false,
        when_connected: Vec::new(),
        by_connector: BTreeSet::new(),
        audio: vec!["bluez".to_owned()],
        look: None,
        wallpaper: None,
        interface: None,
    });
    let saved = |edit: Option<ProfileEdit>| match edit {
        Some(ProfileEdit::Save { name, fields, .. }) => (name, *fields),
        other => panic!("a save: {other:?}"),
    };
    let (name, fields) = saved(outputs.save_new("plain", NewSettings::Default));
    assert_eq!(name, "plain");
    assert_eq!(
        fields,
        ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: vec!["A".to_owned(), "B".to_owned()],
            by_connector: BTreeSet::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        }
    );
    outputs.select("office");
    outputs.set_fields(ProfileFields {
        computers: None,
        is_cycled: false,
        when_connected: Vec::new(),
        by_connector: BTreeSet::new(),
        audio: vec!["bluez".to_owned()],
        look: None,
        wallpaper: None,
        interface: None,
    });
    let (_, fields) = saved(outputs.save_new("copy", NewSettings::Shown));
    assert_eq!(fields.audio, ["bluez"]);
    assert!(!fields.is_cycled);
}

#[test]
fn an_output_coming_or_going_ends_the_wait_to_keep() {
    let mut outputs = window();
    let now = Instant::now();
    outputs.tried(now);
    outputs.read_outputs(&[output("A", 0, true), output("B", 1920, false)]);
    assert_eq!(outputs.seconds_to_keep(now), Some(15));
    outputs.read_outputs(&[output("A", 0, true)]);
    assert_eq!(outputs.seconds_to_keep(now), None);
}

#[test]
fn what_was_tried_waits_the_seconds_left() {
    let mut outputs = window();
    let now = Instant::now();
    assert_eq!(outputs.seconds_to_keep(now), None);
    outputs.tried(now);
    assert_eq!(outputs.seconds_to_keep(now), Some(15));
    assert_eq!(
        outputs.seconds_to_keep(now + Duration::from_millis(14_500)),
        Some(1)
    );
    assert_eq!(outputs.seconds_to_keep(now + Duration::from_secs(15)), None);
}

#[test]
fn a_new_resolution_keeps_the_rate_if_it_has_it_and_else_takes_the_fastest() {
    let mode = |width, height, refresh_millihertz| ModeDescription {
        width,
        height,
        refresh_millihertz,
    };
    let mut many = output("A", 0, true);
    many.modes = vec![
        mode(1280, 720, 50_000),
        MODE,
        mode(1920, 1080, 50_000),
        mode(1280, 720, 60_000),
        MODE,
        mode(800, 600, 75_000),
    ];
    let mut arrangement = Arrangement::of(&[many]);
    let output = arrangement
        .output("A")
        .expect("the test's arrangement has the output");
    assert_eq!(
        output.resolutions(),
        [[1920, 1080], [1280, 720], [800, 600]]
    );
    assert_eq!(output.refresh_rates([1920, 1080]), [60_000, 50_000]);
    let set = |arrangement: &mut Arrangement, resolution| {
        arrangement.set_resolution("A", resolution);
        arrangement
            .output("A")
            .expect("the test's arrangement has the output")
            .setup
            .mode
    };
    assert_eq!(
        set(&mut arrangement, [1280, 720]),
        Some(mode(1280, 720, 60_000))
    );
    assert_eq!(
        set(&mut arrangement, [800, 600]),
        Some(mode(800, 600, 75_000))
    );
}

#[test]
fn a_typed_place_is_taken_exactly_where_a_drag_would_catch_an_edge() {
    let mut arrangement = Arrangement::of(&[output("A", 0, true), output("B", 1920, false)]);
    let place = |arrangement: &Arrangement| {
        arrangement
            .output("B")
            .expect("the test's arrangement has the output")
            .setup
            .position
    };
    arrangement.move_to("B", [1920, 40]);
    assert_eq!(place(&arrangement), [1920, 0]);
    arrangement.set_offset("B", [1920, 40]);
    assert_eq!(place(&arrangement), [1920, 40]);
    // Changing something else leaves the offset alone.
    arrangement.set_transform("B", OutputTransform::Turned180);
    assert_eq!(place(&arrangement), [1920, 40]);
    // Apart from the other output, it goes back against it.
    arrangement.set_offset("B", [2500, 40]);
    assert_eq!(place(&arrangement), [1920, 40]);
}

#[test]
fn an_output_slides_only_along_the_side_it_shares_and_only_so_far_as_to_touch() {
    let mut arrangement = Arrangement::of(&[output("A", 0, true), output("B", 1920, false)]);
    assert_eq!(arrangement.offset("B"), [1920, 0]);
    // Beside A: down and up, not across.
    assert_eq!(arrangement.offset_range("B", 0), None);
    assert_eq!(arrangement.offset_range("B", 1), Some(-1079..=1079));
    // The offsets are from the primary one, which does not move.
    assert_eq!(arrangement.offset_range("A", 1), None);
    // Higher than the primary one is below nothing: the offset says so.
    arrangement.set_offset("B", [1920, -1079]);
    assert_eq!(arrangement.offset("B"), [1920, -1079]);
    // Below A: across, not down.
    arrangement.move_to("B", [200, 2000]);
    assert_eq!(arrangement.offset_range("B", 0), Some(-1919..=1919));
    assert_eq!(arrangement.offset_range("B", 1), None);
}

#[test]
fn a_blank_audio_line_is_not_saved() {
    let mut outputs = window();
    let mut fields = outputs.fields();
    fields.audio = vec!["alsa_output".to_owned(), "  ".to_owned()];
    outputs.set_fields(fields);
    let Some(ProfileEdit::Save { fields, .. }) = outputs.save().edit else {
        panic!("a save");
    };
    assert_eq!(fields.audio, ["alsa_output"]);
}

#[test]
fn the_resolution_the_output_prefers_comes_first_though_a_larger_one_is_offered() {
    let mode = |width, height, refresh_millihertz| ModeDescription {
        width,
        height,
        refresh_millihertz,
    };
    let mut television = output("A", 0, true);
    television.modes = vec![
        mode(4096, 2160, 29_970),
        mode(3840, 2160, 60_000),
        mode(3840, 2160, 29_970),
        MODE,
    ];
    television.preferred_mode = Some(mode(3840, 2160, 60_000));
    let arrangement = Arrangement::of(&[television]);
    let output = arrangement
        .output("A")
        .expect("the test's arrangement has the output");
    assert_eq!(
        output.resolutions(),
        [[3840, 2160], [4096, 2160], [1920, 1080]]
    );
    assert_eq!(output.recommended_rate([3840, 2160]), Some(60_000));
    assert_eq!(output.recommended_rate([4096, 2160]), None);
}

/// Returns `outputs` with the profile `name` applied by itself when `listed`
/// are connected.
fn listing(mut outputs: OutputsWindow, name: &str, listed: &[&str]) -> OutputsWindow {
    let mut profiles = outputs.profiles().to_vec();
    for profile in &mut profiles {
        if profile.name == name {
            profile.fields.when_connected =
                listed.iter().map(|&output| output.to_owned()).collect();
        }
    }
    outputs.read_profiles(profiles);
    outputs
}

#[test]
fn of_the_profiles_whose_outputs_are_connected_the_one_listing_most_applies_by_itself() {
    let mut outputs = listing(listing(window(), "office", &["A", "B"]), "single", &["A"]);
    // `single` turns on only A.
    let mut profiles = outputs.profiles().to_vec();
    for profile in &mut profiles {
        if profile.name == "single" {
            profile.layout = layout(&[("A", 0)], &[]);
        }
    }
    outputs.read_profiles(profiles);
    assert_eq!(outputs.auto_apply(), Some(AutoApply::Applies));
    outputs.select("single");
    assert_eq!(
        outputs.auto_apply(),
        Some(AutoApply::Outranked {
            by: "office".to_owned(),
            reason: Outranking::ListsMore,
        })
    );
    let mut fields = outputs.fields();
    fields.when_connected = vec!["B".to_owned(), "A".to_owned()];
    outputs.set_fields(fields);
    assert_eq!(
        outputs.auto_apply(),
        Some(AutoApply::Outranked {
            by: "office".to_owned(),
            reason: Outranking::WrittenFirst,
        }),
        "as many, and office is written first"
    );
    fields = outputs.fields();
    fields.when_connected.clear();
    outputs.set_fields(fields);
    assert_eq!(
        outputs.auto_apply(),
        Some(AutoApply::Outranked {
            by: "office".to_owned(),
            reason: Outranking::ListsMore,
        }),
        "A, which the layout turns on, stays listed"
    );
    let mut outputs = listing(outputs, "away", &["A", "C"]);
    outputs.select("away");
    assert_eq!(outputs.auto_apply(), Some(AutoApply::NotConnected));
    assert_eq!(outputs.connection_choices(), ["A", "B", "C"]);
}

#[test]
fn with_nothing_changed_nothing_is_to_save() {
    let mut outputs = window();
    assert_eq!(outputs.unsaved(), []);
    assert!(!outputs.save().has_changes, "the profile in use");
    outputs.select("single");
    assert!(!outputs.save().has_changes, "a profile not in use");
    let mut fields = outputs.fields();
    fields.is_cycled = false;
    outputs.set_fields(fields);
    assert!(outputs.save().has_changes);
}

#[test]
fn outputs_kept_otherwise_than_the_profile_in_use_says_are_its_layout_to_save_or_apply_again() {
    let mut outputs = window();
    outputs.read_outputs(&[output("B", 0, true), output("A", 1920, false)]);
    assert!(!outputs.is_arranged(), "nothing waits to be applied");
    assert_eq!(outputs.unsaved(), [Unsaved::Layout], "kept, not saved");
    assert!(outputs.save().has_changes);
    assert_eq!(
        outputs.revert(),
        Reverting {
            settings: false,
            profile: Some("office".to_owned())
        },
        "applied again"
    );
    outputs.read_outputs(&[output("A", 0, true), output("B", 1920, false)]);
    assert_eq!(outputs.unsaved(), [], "as it says again");
    outputs.select("single");
    outputs.read_outputs(&[output("B", 0, true), output("A", 1920, false)]);
    assert_eq!(outputs.unsaved(), [], "only the one in use");
}

#[test]
fn what_a_profile_in_use_leaves_to_vaht_is_not_a_change() {
    let mut outputs = window();
    let mut office = profile("office", true, &[]);
    for output in &mut office.layout {
        output.position = None;
        output.is_primary = false;
    }
    let mut off = output("C", 0, false);
    off.is_enabled = false;
    off.mode = None;
    off.position = [500, 500];
    outputs.read_outputs(&[output("A", 0, true), output("B", 1920, false), off]);
    office.layout.push(ProfileOutput {
        entry: None,
        label: "C".to_owned(),
        table: "C".to_owned(),
        connector: Some("C".to_owned()),
        is_enabled: false,
        mode: None,
        position: None,
        scale: 1.0,
        transform: OutputTransform::Normal,
        is_primary: false,
    });
    outputs.read_profiles(vec![office]);
    assert_eq!(outputs.unsaved(), []);
}

/// Returns that every output shows the interface variant `name`.
fn interface_showing(name: &str) -> vaht_ipc::Interface {
    vaht_ipc::Interface {
        variant: Some(vaht_ipc::InterfaceVariantName::named(name)),
        ..vaht_ipc::Interface::default()
    }
}

#[test]
fn the_profile_in_use_saves_the_interface_variants_it_shows_and_reverting_drops_them() {
    let mut outputs = window();
    let mut office = profile("office", true, &[]);
    office.fields.interface = Some(Box::new(interface_showing("top")));
    outputs.read_profiles(vec![office]);
    outputs.read_settings(SettingsNow {
        current_interface: interface_showing("plain"),
        general_interface: interface_showing("top"),
        ..SettingsNow::default()
    });
    assert_eq!(
        outputs.change_target(Part::Interface),
        ChangeTarget::Profile
    );
    assert_eq!(
        outputs.shown_interface(),
        interface_showing("plain"),
        "as vaht says"
    );
    assert_eq!(outputs.unsaved(), [Unsaved::Interface]);
    let Some(ProfileEdit::Save { fields, .. }) = outputs.save().edit else {
        panic!("a save");
    };
    assert_eq!(
        fields.interface.as_deref(),
        Some(&interface_showing("plain"))
    );
    assert!(outputs.revert().settings, "vaht drops the change");
}

#[test]
fn a_profile_not_in_use_keeps_its_interface_changes_and_starts_with_those_shown() {
    let mut outputs = window();
    outputs.read_settings(SettingsNow {
        general_interface: interface_showing("top"),
        ..SettingsNow::default()
    });
    outputs.select("single");
    let edits = |name: &str| {
        vec![vaht_ipc::Interface::assigning(
            &vaht_ipc::Scope::default(),
            Some(&vaht_ipc::InterfaceVariantName::named(name)),
        )]
    };
    assert_eq!(
        outputs.edit_interface(edits("plain")),
        Ok(edits("plain")),
        "for vaht: the settings' own"
    );
    outputs.set_carried(Part::Interface, Carry::AsShown);
    assert_eq!(outputs.shown_interface(), interface_showing("top"));
    assert_eq!(outputs.edit_interface(edits("plain")), Ok(Vec::new()));
    assert_eq!(outputs.shown_interface(), interface_showing("plain"));
    assert_eq!(outputs.unsaved(), [Unsaved::Interface]);
    outputs.set_carried(Part::Interface, Carry::None);
    assert_eq!(outputs.unsaved(), []);
}

#[test]
fn the_outputs_a_profile_turns_on_are_the_ones_it_cannot_do_without() {
    let mut outputs = window();
    outputs.select("away");
    assert_eq!(
        outputs.required_connections(),
        ["A", "B", "C"],
        "every output it turns on, connected or not"
    );
    outputs.arrangement_mut().set_enabled("B", false);
    assert_eq!(
        outputs.required_connections(),
        ["A", "C"],
        "an output turned off in the layout is no longer waited for"
    );
    outputs.select_live();
    assert_eq!(outputs.required_connections(), Vec::<String>::new());
}

#[test]
fn a_built_in_screen_is_called_that_and_a_model_that_is_only_a_number_is_left_out() {
    let described = |connector: &str, model: &str| {
        let arrangement = Arrangement::of(&[OutputDescription {
            make: "Maker".to_owned(),
            model: model.to_owned(),
            ..output(connector, 0, true)
        }]);
        let output = &arrangement.outputs()[0];
        (output.known_as().to_owned(), output.title())
    };
    assert_eq!(
        described("eDP-1", "0x1600"),
        (
            "Built-in display".to_owned(),
            "eDP-1 · Built-in display".to_owned()
        )
    );
    assert_eq!(
        described("DP-2", "0x1600"),
        (String::new(), "DP-2".to_owned())
    );
    assert_eq!(
        described("DP-2", "E2416H"),
        ("E2416H".to_owned(), "DP-2 · Maker E2416H".to_owned())
    );
}

#[test]
fn of_profiles_listing_as_many_the_one_naming_this_computer_applies_and_others_never_do() {
    let name = |text: &str| -> vaht_ipc::ComputerName { text.parse().expect("a name") };
    let mut outputs = listing(listing(window(), "office", &["A"]), "single", &["A"]);
    let mut profiles = outputs.profiles().to_vec();
    for profile in &mut profiles {
        profile.layout = layout(&[("A", 0)], &[]);
        if profile.name == "single" {
            profile.fields.computers = Some(vaht_ipc::Computers::only(name("legion")));
        }
    }
    outputs.read_computer(vaht_ipc::ThisComputer::HostName {
        name: name("legion"),
    });
    outputs.read_profiles(profiles.clone());
    outputs.select("office");
    assert_eq!(
        outputs.auto_apply(),
        Some(AutoApply::Outranked {
            by: "single".to_owned(),
            reason: Outranking::NamesThisComputer,
        })
    );
    outputs.read_computer(vaht_ipc::ThisComputer::HostName { name: name("desk") });
    assert_eq!(outputs.auto_apply(), Some(AutoApply::Applies));
    assert_eq!(
        outputs.move_selected(CycleStep::Later),
        outputs
            .profiles()
            .iter()
            .position(|profile| profile.name == "away")
            .map(|index| ProfileEdit::Move {
                name: "office".to_owned(),
                index,
            }),
        "past the one for another computer"
    );
    let mut profiles = outputs.profiles().to_vec();
    for profile in &mut profiles {
        profile.layout = layout(&[("A", 0), ("B", 1920)], &[]);
        let off = &mut profile.layout[1];
        (off.entry, off.is_enabled) = (None, false);
    }
    outputs.read_profiles(profiles);
    outputs.select("single");
    assert_eq!(outputs.connection_choices(), ["A"], "B is only off here");
    assert!(outputs.arrangement().output("B").is_none());
    assert_eq!(outputs.auto_apply(), Some(AutoApply::Elsewhere));
    assert_eq!(outputs.applicable(), None);
}
