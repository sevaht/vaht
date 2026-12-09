use std::time::{Duration, Instant};

use vaht_ipc::{
    ModeDescription, OutputDescription, OutputTransform, ProfileDescription, ProfileEdit,
    ProfileFields, ProfileLayout,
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
    let right = arrangement.output("B").expect("B");
    assert!(right.setup.is_primary);
    assert_eq!(right.setup.position, [0, 0]);
    arrangement.set_enabled("B", false);
    assert!(arrangement.output("B").expect("B").setup.is_enabled);
    arrangement.set_enabled("A", true);
    assert_eq!(positions(&arrangement), [[1920, 0], [0, 0]]);
}

/// Returns a profile, its outputs here unless `missing` names one.
fn profile(name: &str, is_applied: bool, missing: &[&str]) -> ProfileDescription {
    ProfileDescription {
        name: name.to_owned(),
        fields: ProfileFields {
            is_cycled: true,
            is_automatic: false,
            audio: Vec::new(),
            look: None,
            wallpaper: None,
        },
        connections: Vec::new(),
        missing: missing.iter().map(|&output| output.to_owned()).collect(),
        is_applied,
        layout: Vec::new(),
    }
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

#[test]
fn a_profile_takes_the_arrangement_only_from_itself_or_one_made_by_hand() {
    let mut outputs = window();
    let layout = |edit: Option<ProfileEdit>| match edit {
        Some(ProfileEdit::Save { layout, .. }) => layout,
        other => panic!("a save: {other:?}"),
    };
    assert_eq!(layout(outputs.save()), ProfileLayout::AsTheOutputsAre);
    outputs.select("single");
    assert_eq!(
        layout(outputs.save()),
        ProfileLayout::Unchanged,
        "office is what the outputs show"
    );
    outputs.select("away");
    assert_eq!(layout(outputs.save()), ProfileLayout::Unchanged);
    // Arranged by hand: no profile is applied.
    outputs.read_profiles(vec![
        profile("office", false, &[]),
        profile("single", false, &[]),
        profile("away", false, &["C"]),
    ]);
    outputs.select("single");
    let layout = |edit: Option<ProfileEdit>| match edit {
        Some(ProfileEdit::Save { layout, .. }) => layout,
        other => panic!("a save: {other:?}"),
    };
    assert_eq!(layout(outputs.save()), ProfileLayout::AsTheOutputsAre);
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
        is_cycled: false,
        is_automatic: false,
        audio: vec!["bluez".to_owned()],
        look: None,
        wallpaper: None,
    });
    let saved = |edit: Option<ProfileEdit>| match edit {
        Some(ProfileEdit::Save { name, fields, .. }) => (name, fields),
        other => panic!("a save: {other:?}"),
    };
    let (name, fields) = saved(outputs.save_new("plain", NewSettings::Default));
    assert_eq!(name, "plain");
    assert_eq!(
        fields,
        ProfileFields {
            is_cycled: true,
            is_automatic: true,
            audio: Vec::new(),
            look: None,
            wallpaper: None,
        }
    );
    outputs.select("office");
    outputs.set_fields(ProfileFields {
        is_cycled: false,
        is_automatic: false,
        audio: vec!["bluez".to_owned()],
        look: None,
        wallpaper: None,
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
    let output = arrangement.output("A").expect("A");
    assert_eq!(
        output.resolutions(),
        [[1920, 1080], [1280, 720], [800, 600]]
    );
    assert_eq!(output.refresh_rates([1920, 1080]), [60_000, 50_000]);
    let set = |arrangement: &mut Arrangement, resolution| {
        arrangement.set_resolution("A", resolution);
        arrangement.output("A").expect("A").setup.mode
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
    let place = |arrangement: &Arrangement| arrangement.output("B").expect("B").setup.position;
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
    let Some(ProfileEdit::Save { fields, .. }) = outputs.save() else {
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
    let output = arrangement.output("A").expect("A");
    assert_eq!(
        output.resolutions(),
        [[3840, 2160], [4096, 2160], [1920, 1080]]
    );
    assert_eq!(output.recommended_rate([3840, 2160]), Some(60_000));
    assert_eq!(output.recommended_rate([4096, 2160]), None);
}
