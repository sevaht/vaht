use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;
use vaht_ipc::{
    ModeDescription, OutputDescription, OutputTransform, ProfileDescription, ProfileFields,
    ProfileLayout, ProfileMode, ProfileOutput, Wallpapers,
};

use super::*;
use vaht_ipc::{ConfigEdit, ConfigPath, Look};
use vaht_settings_model::outputs::SettingsNow;

use crate::outputs::link::Reading;

mod buttons;
mod closing;
mod interface;
mod keyboard;
mod style;
mod wallpaper;

/// Returns the changes of the settings the window sent, all of them.
fn edits_sent(link: &FakeLink) -> Vec<ConfigEdit> {
    link.sent
        .borrow()
        .iter()
        .filter_map(|command| match command {
            Command::EditSettings(edits) => Some(edits.clone()),
            Command::Reload
            | Command::Apply(_)
            | Command::Arrange(_)
            | Command::Keep
            | Command::Revert
            | Command::Edit(_)
            | Command::UseSink(_)
            | Command::Complete(_)
            | Command::SaveSettings
            | Command::RevertSettings
            | Command::StyleOptions(_) => None,
        })
        .flatten()
        .collect()
}

/// The two columns of the Style and Wallpaper tabs.
#[derive(Debug, Clone, Copy)]
enum Column {
    /// Every output's.
    Default,
    /// The selected output's.
    Output,
}

impl Column {
    /// Returns where its controls come among those of the same label: the
    /// Default's first.
    const fn index(self) -> usize {
        match self {
            Self::Default => 0,
            Self::Output => 1,
        }
    }
}

/// Returns the control labeled `label` in `column`.
fn in_column<'tree>(
    harness: &'tree Harness<'_>,
    column: Column,
    label: &'tree str,
) -> egui_kittest::Node<'tree> {
    harness
        .get_all_by_label(label)
        .nth(column.index())
        .unwrap_or_else(|| panic!("{label} in the {column:?} column"))
}

/// Selects the output `name` by clicking it in the picture.
fn choose_output(harness: &mut Harness<'_>, name: &str) {
    harness.get_by_label(&format!("Output {name}")).click();
    harness.run();
}

/// Asserts that each of `labels` sits at the same height in both columns.
fn assert_columns_line_up(harness: &Harness<'_>, labels: &[&str]) {
    for label in labels {
        let top = |column| in_column(harness, column, label).rect().top();
        assert_eq!(
            top(Column::Default),
            top(Column::Output),
            "{label} is level in both columns"
        );
    }
}

/// Returns the path written as `text`.
fn key(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("a key")
}

/// A line to a pretend vaht.
///
/// What the window sends is kept, and what it is to be told is handed over.
#[derive(Debug, Clone, Default)]
struct FakeLink {
    /// What the window sent.
    sent: Rc<RefCell<Vec<Command>>>,
    /// What it has yet to be told.
    to_tell: Rc<RefCell<VecDeque<Update>>>,
}

impl Link for FakeLink {
    fn send(&self, command: Command) {
        self.sent.borrow_mut().push(command);
    }

    fn receive(&self) -> Option<Update> {
        self.to_tell.borrow_mut().pop_front()
    }
}

/// The mode every output here has.
const MODE: ModeDescription = ModeDescription {
    width: 1920,
    height: 1080,
    refresh_millihertz: 59_951,
};

/// Returns an output on `connector` at `x`.
fn output(connector: &str, x: i32) -> OutputDescription {
    OutputDescription {
        connector: connector.to_owned(),
        make: "Maker".to_owned(),
        model: "Model".to_owned(),
        serial: String::new(),
        is_enabled: true,
        is_primary: x == 0,
        mode: Some(MODE),
        modes: vec![MODE],
        preferred_mode: Some(MODE),
        position: [x, 0],
        scale: 1.0,
        transform: OutputTransform::Normal,
        is_scanned_out: false,
    }
}

/// Returns the layout of a profile that sets the outputs up as they are:
/// HDMI-A-1, primary, left of DP-2.
fn side_by_side() -> Vec<ProfileOutput> {
    [("HDMI-A-1", 0), ("DP-2", 1920)]
        .into_iter()
        .enumerate()
        .map(|(entry, (connector, x))| ProfileOutput {
            entry: Some(entry),
            label: connector.to_owned(),
            connector: Some(connector.to_owned()),
            is_enabled: true,
            mode: None,
            position: Some([x, 0]),
            scale: 1.0,
            transform: OutputTransform::Normal,
            is_primary: x == 0,
        })
        .collect()
}

/// Returns a profile with its outputs connected, set up as they are.
fn profile(name: &str, is_applied: bool, audio: &[&str]) -> ProfileDescription {
    ProfileDescription {
        name: name.to_owned(),
        fields: ProfileFields {
            is_cycled: true,
            when_connected: Vec::new(),
            audio: audio.iter().map(|&pattern| pattern.to_owned()).collect(),
            look: None,
            wallpaper: None,
            interface: None,
        },
        missing: Vec::new(),
        is_applied,
        layout: side_by_side(),
    }
}

/// Returns the wallpapers `value` says.
fn wallpapers(value: &serde_json::Value) -> Wallpapers {
    serde_json::from_value(value.clone()).expect("valid")
}

/// Returns the look of the style `dark` everywhere.
fn dark() -> Look {
    Look {
        style: Some("dark".to_owned()),
        ..Look::default()
    }
}

/// Returns what vaht says.
///
/// Two outputs, three workspaces, two profiles (the first in use, neither with
/// wallpapers of its own), one sink, and the settings' wallpapers as
/// `wallpaper` says.
fn reading(wallpaper: &serde_json::Value) -> Reading {
    let workspaces = [(1, "1", true), (2, "Games", false), (3, "3", false)];
    Reading {
        settings: SettingsNow {
            current_look: dark(),
            general_look: dark(),
            current_wallpaper: wallpapers(wallpaper),
            general_wallpaper: wallpapers(wallpaper),
            ..SettingsNow::default()
        },
        styles: vec!["dark".to_owned(), "default".to_owned(), "light".to_owned()],
        outputs: vec![output("HDMI-A-1", 0), output("DP-2", 1920)],
        profiles: vec![
            profile("office", true, &["alsa_output\\.pci-", "bluez"]),
            profile("single", false, &[]),
        ],
        workspaces: workspaces
            .map(|(number, name, is_current)| WorkspaceDescription {
                number,
                name: name.to_owned(),
                is_current,
            })
            .to_vec(),
        directory: PathBuf::from("/nonexistent"),
        sinks: Ok(vec![Sink {
            name: "alsa_output.pci-0.analog-stereo".to_owned(),
            description: "Built-in Speakers".to_owned(),
        }]),
        buttons: BTreeMap::new(),
        built_in_buttons: BTreeMap::new(),
        menus: Vec::new(),
    }
}

/// Returns a window told what `reading` says.
fn window_of(reading: Reading) -> (OutputsApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(reading)));
    (
        OutputsApp::new(link.clone(), egui::Context::default()),
        link,
    )
}

/// Returns a window told of two outputs, two profiles and one sink, the
/// wallpaper an image.
fn window() -> (OutputsApp<FakeLink>, FakeLink) {
    window_of(reading(&json!({ "image": "~/sky.png" })))
}

/// Shows the profile `title` chosen from the list.
fn choose(harness: &mut Harness<'_>, title: &str) {
    harness.get_by_label("Profile:").click();
    harness.run();
    harness.get_by_label(title).click();
    harness.run();
}

/// Shows the tab `title`.
fn open_tab(harness: &mut Harness<'_>, title: &str) {
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, title)
        .click();
    harness.run();
}

/// Returns a harness drawing `app` at the size of the window.
fn harness_of(app: &mut OutputsApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        // As often as an output shows frames, for what is held down.
        .with_step_dt(1.0 / 60.0)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

#[test]
fn the_window_shows_the_outputs_the_profiles_and_what_each_pattern_finds() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output HDMI-A-1");
    harness.get_by_label("Output DP-2");
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Profile \"office\"");
    harness.get_by_label("matches Built-in Speakers");
    harness.get_by_label("matches no device now");
    harness.get_by_label("Save to \"office\"");
}

#[test]
fn choosing_a_profile_shows_it_and_applying_it_tries_it_to_be_kept() {
    let (mut app, link) = window();
    let link_of_harness = link.clone();
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    assert!(link.sent.borrow().is_empty(), "shown, not applied");
    harness.get_by_label("Save to \"single\"");
    harness.get_by_label_contains("Not in use:");
    harness.get_by_label("Apply profile").click();
    harness.run();
    assert_eq!(
        link.sent.borrow().as_slice(),
        [Command::Apply("single".to_owned())]
    );
    link_of_harness
        .to_tell
        .borrow_mut()
        .push_back(Update::Tried);
    // The countdown keeps asking to be drawn again, so a step at a time.
    harness.step();
    harness.step();
    harness.get_by_label("Keep").click();
    harness.step();
    harness.step();
    assert_eq!(link.sent.borrow().last(), Some(&Command::Keep));
}

#[test]
fn escape_goes_back_from_what_was_tried() {
    let (mut app, link) = window();
    let link_of_harness = link.clone();
    let mut harness = harness_of(&mut app);
    link_of_harness
        .to_tell
        .borrow_mut()
        .push_back(Update::Tried);
    harness.step();
    harness.step();
    harness.get_by_label("Keep these output settings?");
    harness.key_press(egui::Key::Escape);
    harness.step();
    harness.step();
    assert_eq!(link.sent.borrow().last(), Some(&Command::Revert));
    assert!(
        harness
            .query_by_label("Keep these output settings?")
            .is_none()
    );
}

#[test]
fn a_profile_is_given_the_wallpapers_shown_and_has_them_taken_away_again() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Not carried: the outputs show the default wallpapers.");
    harness.get_by_label("Carry the wallpapers shown").click();
    harness.run();
    harness.get_by_label("Default: ");
    harness.get_by_label("~/sky.png, fill, on ");
    harness.get_by_label("Remove wallpaper").click();
    harness.run();
    harness.get_by_label("Carry the wallpapers shown").click();
    harness.run();
    harness.get_by_label("Save to \"office\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    let image = fields
        .wallpaper
        .as_ref()
        .and_then(|wallpaper| wallpaper.image.as_deref());
    assert_eq!(image, Some("~/sky.png"));
    assert_eq!(fields.look, None, "the style is left as it was");
}

#[test]
fn a_profile_is_given_the_style_shown_and_has_it_taken_away_again() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Not carried: the outputs keep the default style.");
    harness.get_by_label("Carry the style shown").click();
    harness.run();
    harness.get_by_label("dark");
    harness.get_by_label("Changes on the Style tab go into the profile.");
    harness.get_by_label("Remove style").click();
    harness.run();
    harness.get_by_label("Carry the style shown").click();
    harness.run();
    harness.get_by_label("Save to \"office\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    let style = fields.look.as_ref().and_then(|look| look.style.as_deref());
    assert_eq!(style, Some("dark"));
}

#[test]
fn a_new_profile_starts_without_the_selected_ones_audio() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Profiles…").click();
    harness.run();
    harness.get_by_label("New profile…").click();
    harness.run();
    harness.get_by_label("Name of the new profile").focus();
    harness
        .get_by_label("Name of the new profile")
        .type_text("plain");
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { name, fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    assert_eq!(name, "plain");
    assert!(fields.audio.is_empty(), "office's audio left behind");
    assert!(fields.is_cycled);
    assert_eq!(
        fields.when_connected,
        ["HDMI-A-1", "DP-2"],
        "the outputs on"
    );
}

#[test]
fn saving_as_a_new_profile_can_be_cancelled_or_named() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Save as new profile…").click();
    harness.run();
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(harness.query_by_label("Name of the new profile").is_none());
    harness.get_by_label("Save as new profile…").click();
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Name of the new profile").is_none());
    harness.get_by_label("Save as new profile…").click();
    harness.run();
    harness.get_by_label("Name of the new profile").focus();
    harness
        .get_by_label("Name of the new profile")
        .type_text("office 2");
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { name, fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    assert_eq!(name, "office 2");
    assert_eq!(
        fields.audio,
        ["alsa_output\\.pci-", "bluez"],
        "office's settings"
    );
}

#[test]
fn turning_an_output_off_is_applied_as_an_arrangement() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("On").click();
    harness.run();
    harness.get_by_label("Apply layout").click();
    harness.run();
    let sent = link.sent.borrow();
    let [Command::Arrange(outputs)] = sent.as_slice() else {
        panic!("an arrangement: {sent:?}");
    };
    assert_eq!(
        outputs
            .iter()
            .map(|output| (
                output.connector.as_str(),
                output.is_enabled,
                output.is_primary
            ))
            .collect::<Vec<_>>(),
        [("HDMI-A-1", false, false), ("DP-2", true, true)]
    );
}

#[test]
fn resolutions_rates_and_scales_are_named_apart() {
    type App = OutputsApp<FakeLink>;
    assert_eq!(App::resolution_name([1920, 1080]), "1920×1080");
    assert_eq!(App::rate_name(59_951), "59.95 Hz");
    assert_eq!(App::rate_name(60_000), "60 Hz");
    assert_eq!(App::scale_name(1.25), "125%");
}

#[test]
fn a_pattern_finding_several_devices_says_which_and_that_the_first_is_used() {
    let (mut app, link) = window();
    let sink = |name: &str| Sink {
        name: format!("alsa_output.pci-{name}"),
        description: name.to_owned(),
    };
    if let Some(Update::Reading(reading)) = link.to_tell.borrow_mut().front_mut() {
        reading.sinks = Ok(vec![sink("Speakers"), sink("Television")]);
    }
    let mut harness = harness_of(&mut app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("matches 2 devices, and the first is used: Speakers, Television");
}

#[test]
fn an_arrow_steps_the_position_along_the_shared_side() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    harness.get_by_label("Increase Y").click();
    harness.run();
    harness.get_by_label("Apply layout").click();
    harness.run();
    let sent = link.sent.borrow();
    let [Command::Arrange(outputs)] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(outputs[1].position, [1920, 1]);
}

#[test]
fn a_dragged_output_moves_and_its_position_follows_before_it_is_let_go() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    let start = harness.get_by_label("Output DP-2").rect().center();
    harness.drag_at(start);
    harness.run();
    // Far down: past the primary one's side to below it.
    harness.hover_at(start + egui::vec2(-300.0, 200.0));
    harness.run();
    let dragged = harness.get_by_label("Output DP-2").rect().center();
    let other = harness.get_by_label("Output HDMI-A-1").rect().center();
    assert!(dragged.y > other.y, "{dragged:?} is not below {other:?}");
    harness.get_by_label(
        "From the primary output. It slides along the side it shares; drag it to another side.",
    );
    assert!(
        harness
            .get_by_label("Increase Y")
            .accesskit_node()
            .is_disabled()
    );
    harness.drop_at(start + egui::vec2(-300.0, 200.0));
    harness.run();
}

/// Returns the Y position `link` was last asked to arrange the second output
/// at, once Apply in `harness` is pressed.
fn applied_y(harness: &mut Harness<'_>, link: &FakeLink) -> i32 {
    harness.get_by_label("Apply layout").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Arrange(outputs)) = sent.last() else {
        panic!("{sent:?}");
    };
    outputs[1].position[1]
}

#[test]
fn the_keyboards_arrows_step_the_position_while_it_is_being_typed() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Y")
        .focus();
    harness.run();
    for _ in 0..3 {
        harness.key_press(egui::Key::ArrowUp);
    }
    harness.key_press(egui::Key::ArrowDown);
    harness.key_press(egui::Key::PageUp);
    harness.run();
    let field = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Y");
    assert!(field.is_focused(), "the arrows are the field's");
    assert_eq!(applied_y(&mut harness, &link), 12);
}

#[test]
fn a_spinners_arrows_are_for_the_pointer_and_leave_the_focus_in_its_field() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    let arrow = harness.get_by_label("Increase Y").rect().center();
    harness.hover_at(arrow);
    harness.drag_at(arrow);
    harness.drop_at(arrow);
    harness.run();
    let is_in_the_field = |harness: &Harness<'_>| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::TextInput, "Y")
            .is_focused()
    };
    assert!(is_in_the_field(&harness));
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(!is_in_the_field(&harness));
    for name in ["Increase Y", "Decrease Y"] {
        assert!(!harness.get_by_label(name).is_focused(), "{name}");
    }
}

#[test]
fn a_held_arrow_keeps_stepping_until_let_go() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    let arrow = harness.get_by_label("Increase Y").rect().center();
    harness.hover_at(arrow);
    harness.drag_at(arrow);
    // Two seconds at sixty frames a second: past ten and into the twenties.
    for _ in 0..120 {
        harness.step();
    }
    harness.drop_at(arrow);
    harness.run();
    let held = applied_y(&mut harness, &link);
    assert!((20..=40).contains(&held), "{held}");
}

#[test]
fn adding_a_sink_offers_what_each_choice_finds_and_adds_its_pattern() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Add sink").click();
    harness.run();
    harness.get_by_label("Built-in Speakers").click();
    harness.run();
    harness
        .get_by_label("Only this device (1 connected now)")
        .click();
    harness.run();
    // The new line's field, whose text shows on two of its nodes.
    assert!(
        harness
            .query_all_by_value(r"alsa_output\.pci-0\.analog-stereo$")
            .next()
            .is_some()
    );
}

/// Returns a window told of no sinks, with Add sink open.
fn adding_with_no_sinks<'app>(
    app: &'app mut OutputsApp<FakeLink>,
    link: &FakeLink,
) -> Harness<'app> {
    if let Some(Update::Reading(reading)) = link.to_tell.borrow_mut().front_mut() {
        reading.sinks = Ok(Vec::new());
    }
    let mut harness = harness_of(app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Add sink").click();
    harness.run();
    harness
}

#[test]
fn the_sorts_of_device_are_offered_with_none_connected() {
    let (mut app, link) = window();
    let mut harness = adding_with_no_sinks(&mut app, &link);
    harness.get_by_label("Any Bluetooth device (0 connected now)");
    harness.get_by_label("none were found");
    harness
        .get_by_label("Any USB device (0 connected now)")
        .click();
    harness.run();
    assert!(
        harness
            .query_all_by_value(r"alsa_output\.usb-")
            .next()
            .is_some()
    );
}

#[test]
fn a_pattern_can_be_typed_and_a_blank_one_says_so() {
    let (mut app, link) = window();
    let mut harness = adding_with_no_sinks(&mut app, &link);
    harness.get_by_label("Type a pattern").click();
    harness.run();
    harness.get_by_label("type a regular expression; a blank line is not saved");
}

#[test]
fn the_resolution_the_output_prefers_is_marked() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Resolution").click();
    harness.run();
    harness.get_by_label("1920×1080 (recommended)");
}

/// Returns `name`'s profile, not in use, which sets up `HDMI-A-1` and `TV-1`,
/// which is not connected, side by side.
fn profile_with_one_missing(name: &str) -> ProfileDescription {
    let placed = |connector: Option<&str>, label: &str, x: i32| ProfileOutput {
        entry: Some(0),
        label: label.to_owned(),
        connector: connector.map(str::to_owned),
        is_enabled: true,
        mode: Some(ProfileMode {
            width: 1920,
            height: 1080,
            refresh_millihertz: None,
        }),
        position: Some([x, 0]),
        scale: 1.0,
        transform: OutputTransform::Normal,
        is_primary: x == 0,
    };
    ProfileDescription {
        missing: vec!["TV-1".to_owned()],
        layout: vec![
            placed(Some("HDMI-A-1"), "HDMI-A-1", 0),
            placed(None, "TV-1", 1920),
        ],
        ..profile(name, false, &[])
    }
}

#[test]
fn a_profile_not_in_use_shows_its_outputs_those_not_connected_too() {
    let mut told = reading(&json!({}));
    told.profiles.push(profile_with_one_missing("tv"));
    let (mut app, link) = window_of(told);
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "tv (needs TV-1)");
    harness.get_by_label("Output HDMI-A-1");
    harness.get_by_label("Output TV-1");
    assert!(harness.query_by_label("Output DP-2").is_none());
    assert!(
        harness
            .get_by_label("Apply profile")
            .accesskit_node()
            .is_disabled(),
        "an output it needs is not connected"
    );
    assert!(link.sent.borrow().is_empty());
}

#[test]
fn the_tabs_each_show_their_own() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Resolution");
    open_tab(&mut harness, "Wallpaper");
    harness.get_by_label("Default");
    assert!(harness.query_by_label("Resolution").is_none());
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Carry the wallpapers shown");
    open_tab(&mut harness, "Layout");
    harness.get_by_label("Resolution");
}

#[test]
fn with_no_profile_in_use_the_outputs_as_they_are_are_edited() {
    let mut told = reading(&json!({}));
    for profile in &mut told.profiles {
        profile.is_applied = false;
    }
    let (mut app, link) = window_of(told);
    let mut harness = harness_of(&mut app);
    open_tab(&mut harness, "Profile");
    harness.get_by_label("No profile is in use.");
    assert!(
        harness
            .get_by_label("Save defaults")
            .accesskit_node()
            .is_disabled()
    );
    assert!(link.sent.borrow().is_empty());
}

#[test]
fn the_outputs_that_apply_a_profile_are_ticked_and_it_says_whether_it_would_apply() {
    let mut told = reading(&json!({}));
    told.profiles.push(profile_with_one_missing("tv"));
    let (mut app, _link) = window_of(told);
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "tv (needs TV-1)");
    open_tab(&mut harness, "Profile");
    // The profile turns both on, so it waits for both: neither can be
    // unticked.
    harness.get_by_label("Not every output ticked is connected now.");
    for name in ["HDMI-A-1", "TV-1"] {
        let tick = harness.get_by_label(name);
        assert_eq!(
            tick.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        assert!(tick.accesskit_node().is_disabled(), "{name} is turned on");
    }
}

/// Returns whether the button `label` can be pressed.
fn is_enabled(harness: &Harness<'_>, label: &str) -> bool {
    !harness.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn save_and_revert_are_offered_together_only_while_something_is_not_saved() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    let both = |harness: &Harness<'_>| {
        [
            is_enabled(harness, "Save to \"office\""),
            is_enabled(harness, "Revert"),
        ]
    };
    assert_eq!(both(&harness), [false, false], "nothing changed");
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Include in the profile cycle").click();
    harness.run();
    assert_eq!(both(&harness), [true, true], "the profile changed");
    harness.get_by_label("Revert").click();
    harness.run();
    assert_eq!(both(&harness), [false, false], "dropped");
}

#[test]
fn outputs_kept_otherwise_than_the_profile_in_use_says_are_saved_or_set_back() {
    let mut told = reading(&json!({}));
    told.outputs = vec![output("DP-2", 0), output("HDMI-A-1", 1920)];
    let (mut app, link) = window_of(told);
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Not saved: layout");
    assert!(is_enabled(&harness, "Save to \"office\""));
    harness.get_by_label("Revert").click();
    harness.run();
    assert_eq!(
        link.sent.borrow().last(),
        Some(&Command::Apply("office".to_owned())),
        "applied again, to keep or go back from"
    );
}

#[test]
fn the_tab_and_the_buttons_say_what_they_apply() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Layout");
    harness.get_by_label("Apply layout");
    choose(&mut harness, "single");
    harness.get_by_label("Apply profile");
}
