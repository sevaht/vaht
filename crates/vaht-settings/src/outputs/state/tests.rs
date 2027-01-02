//! Tests of what the Output settings window decides.
//!
//! A pretend vaht answers; each test does what a control does and checks
//! what is sent, and what the window then shows.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use serde_json::json;
use vaht_audio::Sink;
use vaht_ipc::{
    ComputerEdit, Computers, ConfigEdit, ConfigPath, Look, ModeDescription, OutputDescription,
    OutputTransform, ProfileEdit, ProfileFields, ProfileLayout, ProfileOutput, ProfilesOfRemoved,
    Scope, ThisComputer, Wallpapers, WantedMode,
};
use vaht_settings_model::outputs::{Part, SettingsNow};

use super::*;
use crate::outputs::link::{Command, Reading, Update};

mod buttons;
mod closing;
mod frames;
mod interface;
mod style;
mod wallpaper;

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

impl FakeLink {
    /// Has the window told `update`, as the next thing vaht says.
    fn tell(&self, update: Update) {
        self.to_tell.borrow_mut().push_back(update);
    }
}

/// What the window holds, on a pretend vaht.
type State = Outputs<FakeLink>;

/// Changes `state` through `edit` as the window does: then it asks for the
/// options of the styles shown.
fn act(state: &mut State, edit: impl FnOnce(&mut State)) {
    edit(state);
    state.take_updates();
    state.ask_for_shown_options();
}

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
            | Command::EditStyleVariant(_)
            | Command::EditInterfaceVariant(_)
            | Command::EditComputer(_)
            | Command::UseSink(_)
            | Command::Complete(_)
            | Command::SaveSettings
            | Command::RevertSettings
            | Command::StyleOptions(_)
            | Command::PaintFrame(_) => None,
        })
        .flatten()
        .collect()
}

/// Returns the profile edit the window sent last.
fn last_profile_edit(link: &FakeLink) -> ProfileEdit {
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a profile edit: {sent:?}");
    };
    (**edit).clone()
}

/// Returns the fields of the profile the window saved last, with its name.
fn saved_fields(link: &FakeLink) -> (String, ProfileFields) {
    let ProfileEdit::Save { name, fields, .. } = last_profile_edit(link) else {
        panic!("a save: {:?}", link.sent.borrow());
    };
    (name, *fields)
}

/// Returns the path written as `text`.
fn key(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("the test's key is well-formed")
}

/// Returns the edit that sets the setting at `text` to `value`.
fn set(text: &str, value: Value) -> ConfigEdit {
    ConfigEdit::Set {
        path: key(text),
        value,
    }
}

/// Returns the scope of every output on every workspace.
fn everywhere() -> Scope {
    Scope::default()
}

/// Returns the scope of the output `connector` on every workspace.
fn on_output(connector: &str) -> Scope {
    Scope {
        output: Some(connector.to_owned()),
        workspace: None,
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
        vrr: vaht_ipc::Vrr::default(),
        hdr: false,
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
            table: connector.to_owned(),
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
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            by_connector: BTreeSet::new(),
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
fn wallpapers(value: &Value) -> Wallpapers {
    serde_json::from_value(value.clone()).expect("the test's JSON has the type's shape")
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
fn reading(wallpaper: &Value) -> Reading {
    let workspaces = [(1, "1", true), (2, "Games", false), (3, "3", false)];
    Reading {
        settings: SettingsNow {
            current_look: dark(),
            general_look: dark(),
            current_wallpaper: wallpapers(wallpaper),
            general_wallpaper: wallpapers(wallpaper),
            ..SettingsNow::default()
        },
        styles: vec!["dark".to_owned(), "classic".to_owned(), "light".to_owned()],
        outputs: vec![output("HDMI-A-1", 0), output("DP-2", 1920)],
        profiles: vec![
            profile("office", true, &["alsa_output\\.pci-", "bluez"]),
            profile("single", false, &[]),
        ],
        computer: ThisComputer::default(),
        workspaces: workspaces
            .map(|(number, name, is_current)| WorkspaceDescription {
                number,
                name: name.to_owned(),
                is_current,
                window_count: 0,
                wants_attention: false,
                last_focused_window: None,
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

/// Returns a window told what `reading` says, then `more`.
fn window_told(reading: Reading, more: impl IntoIterator<Item = Update>) -> (State, FakeLink) {
    let link = FakeLink::default();
    link.tell(Update::Reading(Box::new(reading)));
    for update in more {
        link.tell(update);
    }
    let mut state = Outputs::new(link.clone());
    act(&mut state, |_| {});
    (state, link)
}

/// Returns a window told what `reading` says, nothing sent yet.
fn window_of(reading: Reading) -> (State, FakeLink) {
    let (state, link) = window_told(reading, []);
    link.sent.borrow_mut().clear();
    (state, link)
}

/// Returns a window told of two outputs, two profiles and one sink, the
/// wallpaper an image.
fn window() -> (State, FakeLink) {
    window_of(reading(&json!({ "image": "~/sky.png" })))
}

/// Returns what each pattern of the selected profile finds, in order.
fn pattern_finds(state: &State) -> Vec<String> {
    state
        .model()
        .fields()
        .audio
        .iter()
        .map(|pattern| PatternFinds::of(pattern, state.sinks()).says)
        .collect()
}

#[test]
fn the_window_shows_the_outputs_the_profiles_and_what_each_pattern_finds() {
    let (state, _link) = window();
    let connectors: Vec<String> = state
        .faces()
        .into_iter()
        .map(|face| face.connector)
        .collect();
    assert_eq!(connectors, ["HDMI-A-1", "DP-2"]);
    assert_eq!(state.selected_name(), Some("office"));
    assert_eq!(
        pattern_finds(&state),
        ["matches Built-in Speakers", "matches no device now"]
    );
    assert_eq!(state.save_label(), "Save to \"office\"");
}

#[test]
fn choosing_a_profile_shows_it_and_applying_it_tries_it_to_be_kept() {
    let (mut state, link) = window();
    act(&mut state, |state| state.choose_profile(Some("single")));
    assert!(link.sent.borrow().is_empty(), "shown, not applied");
    assert_eq!(state.save_label(), "Save to \"single\"");
    assert!(!state.model().edits_live(), "not in use");
    act(&mut state, Outputs::apply_selected);
    assert_eq!(
        link.sent.borrow().as_slice(),
        [Command::Apply("single".to_owned())]
    );
    link.tell(Update::Tried);
    act(&mut state, |_| {});
    assert!(state.seconds_to_keep(Instant::now()).is_some(), "asks");
    act(&mut state, |state| state.answer_keep(true));
    assert_eq!(link.sent.borrow().last(), Some(&Command::Keep));
    assert_eq!(state.seconds_to_keep(Instant::now()), None);
}

#[test]
fn going_back_from_what_was_tried_reverts_it() {
    let (mut state, link) = window();
    link.tell(Update::Tried);
    act(&mut state, |_| {});
    act(&mut state, |state| state.answer_keep(false));
    assert_eq!(link.sent.borrow().last(), Some(&Command::Revert));
    assert_eq!(state.seconds_to_keep(Instant::now()), None);
}

#[test]
fn a_profile_is_given_the_wallpapers_shown_and_has_them_taken_away_again() {
    let (mut state, link) = window();
    assert_eq!(state.carried(Part::Wallpaper), None);
    act(&mut state, |state| state.set_carried(Part::Wallpaper, true));
    let lines = state
        .carried(Part::Wallpaper)
        .expect("the test's change is carried");
    assert_eq!(
        lines.first().map(|line| line.title.as_str()),
        Some("Default")
    );
    act(&mut state, |state| {
        state.set_carried(Part::Wallpaper, false);
    });
    assert_eq!(state.carried(Part::Wallpaper), None);
    act(&mut state, |state| state.set_carried(Part::Wallpaper, true));
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    let image = fields
        .wallpaper
        .as_ref()
        .and_then(|wallpaper| wallpaper.image.as_deref());
    assert_eq!(image, Some("~/sky.png"));
    assert_eq!(fields.look, None, "the style is left as it was");
}

#[test]
fn a_profile_is_given_the_style_shown_and_has_it_taken_away_again() {
    let (mut state, link) = window();
    act(&mut state, |state| state.set_carried(Part::Style, true));
    assert!(state.carried(Part::Style).is_some());
    act(&mut state, |state| state.set_carried(Part::Style, false));
    act(&mut state, |state| state.set_carried(Part::Style, true));
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    let style = fields.look.as_ref().and_then(|look| look.style.as_deref());
    assert_eq!(style, Some("dark"));
}

#[test]
fn a_new_profile_starts_without_the_selected_ones_audio() {
    let (mut state, link) = window();
    act(&mut state, |state| state.start_new(NewSettings::Default));
    act(&mut state, |state| state.type_name("plain"));
    assert!(state.can_name());
    act(&mut state, Outputs::finish_naming);
    let (name, fields) = saved_fields(&link);
    assert_eq!(name, "plain");
    assert!(fields.audio.is_empty(), "office's audio left behind");
    assert!(fields.is_cycled);
    assert_eq!(
        fields.when_connected,
        ["HDMI-A-1", "DP-2"],
        "the outputs on"
    );
    assert_eq!(state.naming(), None);
}

#[test]
fn saving_as_a_new_profile_can_be_cancelled_or_named() {
    let (mut state, link) = window();
    act(&mut state, |state| state.start_new(NewSettings::Shown));
    act(&mut state, Outputs::cancel_naming);
    assert_eq!(state.naming(), None);
    act(&mut state, |state| state.start_new(NewSettings::Shown));
    act(&mut state, |state| state.type_name("office 2"));
    act(&mut state, Outputs::finish_naming);
    let (name, fields) = saved_fields(&link);
    assert_eq!(name, "office 2");
    assert_eq!(
        fields.audio,
        ["alsa_output\\.pci-", "bluez"],
        "office's settings"
    );
}

#[test]
fn a_name_taken_already_cannot_be_given() {
    let (mut state, _link) = window();
    act(&mut state, |state| state.start_new(NewSettings::Shown));
    act(&mut state, |state| state.type_name("single"));
    assert!(!state.can_name());
}

#[test]
fn a_profile_is_renamed_or_deleted() {
    let (mut state, link) = window();
    act(&mut state, Outputs::start_rename);
    assert_eq!(state.naming().map(Naming::name), Some("office"));
    act(&mut state, |state| state.type_name("work"));
    act(&mut state, Outputs::finish_naming);
    assert!(matches!(
        last_profile_edit(&link),
        ProfileEdit::Rename { from, to } if from == "office" && to == "work"
    ));
    let (mut state, link) = window();
    act(&mut state, Outputs::delete_selected);
    assert!(matches!(
        last_profile_edit(&link),
        ProfileEdit::Delete { name } if name == "office"
    ));
}

#[test]
fn turning_an_output_off_is_applied_as_an_arrangement() {
    let (mut state, link) = window();
    assert_eq!(state.output(), Some("HDMI-A-1"), "the primary one, first");
    act(&mut state, |state| {
        state.arrange(|arrangement| arrangement.set_enabled("HDMI-A-1", false));
    });
    assert!(state.is_to_apply());
    act(&mut state, Outputs::apply_layout);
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
        [("HDMI-A-1", Some(false), false), ("DP-2", Some(true), true)]
    );
}

#[test]
fn a_pattern_finding_several_devices_says_which_and_that_the_first_is_used() {
    let mut told = reading(&json!({}));
    let sink = |name: &str| Sink {
        name: format!("alsa_output.pci-{name}"),
        description: name.to_owned(),
    };
    told.sinks = Ok(vec![sink("Speakers"), sink("Television")]);
    let (state, _link) = window_of(told);
    assert_eq!(
        pattern_finds(&state)[0],
        "matches 2 devices, and the first is used: Speakers, Television"
    );
}

/// Returns the position of DP-2 sent once the layout is applied.
fn applied_position(state: &mut State, link: &FakeLink) -> [i32; 2] {
    act(state, Outputs::apply_layout);
    let sent = link.sent.borrow();
    let Some(Command::Arrange(outputs)) = sent.last() else {
        panic!("{sent:?}");
    };
    outputs[1]
        .position
        .expect("the window says where each output on goes")
}

#[test]
fn a_position_is_stepped_along_the_shared_side_only() {
    let (mut state, link) = window();
    act(&mut state, |state| state.select_output("DP-2"));
    let range = |state: &State, axis| {
        state
            .model()
            .arrangement()
            .offset_range("DP-2", axis)
            .map(|range| (*range.start(), *range.end()))
    };
    assert_eq!(
        range(&state, 0),
        None,
        "fixed against HDMI-A-1's right side"
    );
    assert!(range(&state, 1).is_some_and(|(least, most)| least < 0 && most > 0));
    act(&mut state, |state| {
        state.arrange(|arrangement| {
            let [across, _] = arrangement.offset("DP-2");
            arrangement.set_offset("DP-2", [across, 12]);
        });
    });
    assert_eq!(applied_position(&mut state, &link), [1920, 12]);
}

#[test]
fn adding_a_sink_adds_its_pattern_and_a_blank_one_says_so() {
    let (mut state, _link) = window();
    act(&mut state, |state| {
        state.add_pattern(r"alsa_output\.pci-0\.analog-stereo$");
    });
    act(&mut state, |state| state.add_pattern(""));
    let finds = pattern_finds(&state);
    assert_eq!(finds[2], "matches Built-in Speakers");
    assert_eq!(
        finds[3],
        "type a regular expression; a blank line is not saved"
    );
    act(&mut state, |state| state.type_pattern(3, "("));
    assert_eq!(pattern_finds(&state)[3], "not a valid regular expression");
}

#[test]
fn patterns_are_moved_and_removed() {
    let (mut state, _link) = window();
    act(&mut state, |state| state.move_pattern_down(0));
    assert_eq!(
        state.model().fields().audio,
        ["bluez", "alsa_output\\.pci-"]
    );
    act(&mut state, |state| state.move_pattern_down(1));
    assert_eq!(
        state.model().fields().audio,
        ["bluez", "alsa_output\\.pci-"],
        "the last stays last"
    );
    act(&mut state, |state| state.remove_pattern(0));
    assert_eq!(state.model().fields().audio, ["alsa_output\\.pci-"]);
}

#[test]
fn use_now_makes_the_sink_found_the_one_that_sounds() {
    let (mut state, link) = window();
    act(&mut state, |state| {
        state.use_sink("alsa_output.pci-0.analog-stereo");
    });
    assert_eq!(
        link.sent.borrow().last(),
        Some(&Command::UseSink(
            "alsa_output.pci-0.analog-stereo".to_owned()
        ))
    );
}

/// Returns `name`'s profile, not in use, which sets up `HDMI-A-1` and `TV-1`,
/// which is not connected, side by side.
fn profile_with_one_missing(name: &str) -> ProfileDescription {
    let placed = |connector: Option<&str>, label: &str, x: i32| ProfileOutput {
        entry: Some(0),
        label: label.to_owned(),
        table: label.to_owned(),
        connector: connector.map(str::to_owned),
        is_enabled: true,
        mode: Some(WantedMode {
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
    let (mut state, link) = window_of(told);
    assert_eq!(state.profile_title(Some("tv")), "tv (needs TV-1)");
    act(&mut state, |state| state.choose_profile(Some("tv")));
    let faces: Vec<(String, bool)> = state
        .faces()
        .into_iter()
        .map(|face| (face.connector, face.is_missing))
        .collect();
    assert_eq!(
        faces,
        [("HDMI-A-1".to_owned(), false), ("TV-1".to_owned(), true)]
    );
    assert!(
        state.model().applicable().is_none(),
        "an output it needs is not connected"
    );
    assert!(link.sent.borrow().is_empty());
}

#[test]
fn the_outputs_that_apply_a_profile_are_ticked_and_those_it_turns_on_are_fixed() {
    let mut told = reading(&json!({}));
    told.profiles.push(profile_with_one_missing("tv"));
    let (mut state, _link) = window_of(told);
    act(&mut state, |state| state.choose_profile(Some("tv")));
    assert_eq!(
        state.model().auto_apply(),
        Some(vaht_settings_model::outputs::AutoApply::NotConnected)
    );
    for name in ["HDMI-A-1", "TV-1"] {
        assert_eq!(state.connection(name), (true, true), "{name} is turned on");
    }
}

/// Returns what vaht says with a display of its own kind on DP-2, the profile in
/// use finding it by what `label` calls it.
fn reading_with_a_dell(label: &str) -> Reading {
    let mut told = reading(&json!({}));
    for output in &mut told.outputs {
        if output.connector == "DP-2" {
            "Dell Inc.".clone_into(&mut output.make);
        }
    }
    let office = &mut told.profiles[0];
    office.layout[1].label = label.to_owned();
    office.fields.when_connected = vec!["HDMI-A-1".to_owned(), label.to_owned()];
    if label == "DP-2" {
        office.fields.by_connector.insert(label.to_owned());
    }
    told
}

#[test]
fn a_profile_finds_an_output_by_its_connector_once_that_is_chosen_and_saved() {
    let (mut state, link) = window_of(reading_with_a_dell("Dell Inc. Model"));
    act(&mut state, |state| state.select_output("DP-2"));
    assert_eq!(state.model().found_by("DP-2"), Some(OutputKey::Display));
    act(&mut state, |state| {
        state.find_selected_by(OutputKey::Connector);
    });
    assert_eq!(state.model().found_by("DP-2"), Some(OutputKey::Connector));
    assert_eq!(state.unsaved_list(), "profile settings");
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    assert_eq!(fields.by_connector, BTreeSet::from(["DP-2".to_owned()]));

    link.tell(Update::Reading(Box::new(reading_with_a_dell("DP-2"))));
    act(&mut state, |_| {});
    assert_eq!(state.unsaved_list(), "", "as the file now says");
    assert_eq!(state.model().found_by("DP-2"), Some(OutputKey::Connector));
}

#[test]
fn an_output_found_by_its_connector_leaves_nothing_unsaved_once_it_is_off() {
    let (mut state, link) = window_of(reading_with_a_dell("DP-2"));
    act(&mut state, |state| {
        state.edit_fields(|fields| fields.is_cycled = false);
    });
    let mut saved = reading_with_a_dell("DP-2");
    saved.outputs[1].is_enabled = false;
    let office = &mut saved.profiles[0];
    office.fields.is_cycled = false;
    office.fields.by_connector.clear();
    office.layout[1].entry = None;
    office.layout[1].is_enabled = false;
    link.tell(Update::Reading(Box::new(saved)));
    act(&mut state, |_| {});
    assert_eq!(state.unsaved_list(), "");
}

#[test]
fn what_a_profile_finds_an_output_by_is_offered_only_where_there_is_a_choice() {
    let (mut state, _link) = window_of(reading(&json!({})));
    assert_eq!(
        state.model().found_by("DP-2"),
        None,
        "two that are the same"
    );
    (state, _) = window_of(reading_with_a_dell("DP-2"));
    assert!(state.model().found_by("DP-2").is_some());
    act(&mut state, |state| {
        state.arrange(|arrangement| arrangement.set_enabled("DP-2", false));
    });
    assert_eq!(state.model().found_by("DP-2"), None, "turned off");
    act(&mut state, |state| state.choose_profile(None));
    assert_eq!(state.model().found_by("HDMI-A-1"), None, "no profile");
}

#[test]
fn with_no_profile_in_use_the_outputs_as_they_are_are_edited() {
    let mut told = reading(&json!({}));
    for profile in &mut told.profiles {
        profile.is_applied = false;
    }
    let (state, link) = window_of(told);
    assert_eq!(state.selected_name(), None);
    assert_eq!(state.save_label(), "Save defaults");
    assert!(!state.can_save());
    assert!(link.sent.borrow().is_empty());
}

#[test]
fn save_and_revert_are_offered_together_only_while_something_is_not_saved() {
    let (mut state, _link) = window();
    let both = |state: &State| [state.can_save(), !state.unsaved_list().is_empty()];
    assert_eq!(both(&state), [false, false], "nothing changed");
    act(&mut state, |state| {
        state.edit_fields(|fields| fields.is_cycled = false);
    });
    assert_eq!(both(&state), [true, true], "the profile changed");
    act(&mut state, Outputs::revert);
    assert_eq!(both(&state), [false, false], "dropped");
}

#[test]
fn outputs_kept_otherwise_than_the_profile_in_use_says_are_saved_or_set_back() {
    let mut told = reading(&json!({}));
    told.outputs = vec![output("DP-2", 0), output("HDMI-A-1", 1920)];
    let (mut state, link) = window_of(told);
    assert_eq!(state.unsaved_list(), "layout");
    assert!(state.can_save());
    act(&mut state, Outputs::revert);
    assert_eq!(
        link.sent.borrow().last(),
        Some(&Command::Apply("office".to_owned())),
        "applied again, to keep or go back from"
    );
}

#[test]
fn the_tabs_go_round_either_way() {
    let (mut state, _link) = window();
    act(&mut state, |state| state.show_tab(state.tab().after(1)));
    assert_eq!(state.tab(), Tab::Wallpaper);
    act(&mut state, |state| {
        state.show_tab(state.tab().after(Tab::ALL.len() - 1));
    });
    act(&mut state, |state| {
        state.show_tab(state.tab().after(Tab::ALL.len() - 1));
    });
    assert_eq!(state.tab(), Tab::Profile, "back round from the first");
}

#[test]
fn a_refused_change_is_shown() {
    let (mut state, link) = window();
    link.tell(Update::Refused("no such workspace".to_owned()));
    act(&mut state, |_| {});
    assert_eq!(state.problem(), Some("no such workspace"));
}

#[test]
fn a_reading_after_the_first_keeps_the_output_selected() {
    let (mut state, link) = window();
    act(&mut state, |state| state.select_output("DP-2"));
    link.tell(Update::Reading(Box::new(reading(&json!({})))));
    act(&mut state, |_| {});
    assert_eq!(state.output(), Some("DP-2"));
}

#[test]
fn an_image_picked_in_the_configuration_directory_is_written_from_there() {
    let mut told = reading(&json!({}));
    told.directory = "/etc/vaht".into();
    let (mut state, _link) = window_of(told);
    for (picked, written) in [
        ("/etc/vaht/wallpapers/sky.png", "wallpapers/sky.png"),
        ("/srv/sky.png", "/srv/sky.png"),
    ] {
        act(&mut state, |state| {
            state.pick_image(&Scope::default(), Path::new(picked));
        });
        let image = state.wallpaper_of(&Scope::default()).image;
        assert_eq!(image.as_deref(), Some(written));
    }
}

/// Returns the computer `name`.
fn computer(name: &str) -> ComputerName {
    name.parse().expect("the test's names are names")
}

/// Returns a window on the computer `legion`, `office` in use on any, `single`
/// only for `attic`, and `both` for `attic` and `desk`.
fn window_of_several_computers() -> (State, FakeLink) {
    let for_computers = |name: &str, names: &[&str]| {
        let mut described = profile(name, false, &[]);
        let names: Vec<ComputerName> = names.iter().map(|name| computer(name)).collect();
        described.fields.computers = Computers::try_from(names).ok();
        described
    };
    let mut told = reading(&json!({ "image": "~/sky.png" }));
    told.computer = ThisComputer::HostName {
        name: computer("legion"),
    };
    told.profiles = vec![
        profile("office", true, &[]),
        for_computers("single", &["attic"]),
        for_computers("both", &["attic", "desk"]),
    ];
    window_of(told)
}

/// Returns the computer edit the window sent last.
fn last_computer_edit(link: &FakeLink) -> ComputerEdit {
    let sent = link.sent.borrow();
    let Some(Command::EditComputer(edit)) = sent.last() else {
        panic!("a computer edit: {sent:?}");
    };
    edit.clone()
}

#[test]
fn profiles_for_other_computers_are_apart_and_can_be_changed_but_not_applied() {
    let (mut state, link) = window_of_several_computers();
    let listed = state.profile_choices();
    assert_eq!(listed.here, [Some("office".to_owned())]);
    assert_eq!(listed.elsewhere, ["single", "both"]);
    assert_eq!(state.profile_title(Some("both")), "both (attic, desk)");
    state.choose_profile(Some("single"));
    assert!(state.selected_for_others().is_some());
    state.apply_selected();
    assert!(link.sent.borrow().is_empty(), "it is for another computer");
    // Ticked here, and then only here.
    state.set_used_on(&computer("legion"), true);
    state.set_used_on(&computer("attic"), false);
    state.set_used_on(&computer("legion"), false);
    act(&mut state, State::save);
    let (name, fields) = saved_fields(&link);
    assert_eq!(name, "single");
    assert_eq!(
        fields.computers,
        Some(Computers::only(computer("legion"))),
        "the last stays"
    );
}

#[test]
fn a_copy_of_another_computers_profile_is_for_this_one() {
    let (mut state, link) = window_of_several_computers();
    state.choose_profile(Some("single"));
    state.start_new(NewSettings::Shown);
    state.type_name("both");
    assert!(!state.can_name());
    assert_eq!(
        state.whose_name().as_deref(),
        Some("There is a \"both\" already, for attic, desk.")
    );
    state.type_name("mine");
    assert_eq!(state.whose_name(), None);
    state.finish_naming();
    let ProfileEdit::Save { fields, layout, .. } = last_profile_edit(&link) else {
        panic!("a save: {:?}", link.sent.borrow());
    };
    assert_eq!(fields.computers, Some(Computers::only(computer("legion"))));
    let ProfileLayout::Given { copied_from, .. } = layout else {
        panic!("a layout of its own: {layout:?}");
    };
    assert_eq!(copied_from.as_deref(), Some("single"));
}

#[test]
fn a_computer_is_renamed_or_removed_once_nothing_is_unsaved() {
    let (mut state, link) = window_of_several_computers();
    state.list_computers();
    let known = state.model().known_computers();
    let names: Vec<&str> = known.iter().map(|known| known.name.as_str()).collect();
    assert_eq!(names, ["legion", "attic", "desk"]);
    let attic = computer("attic");
    state.start_rename_computer(&attic);
    for (typed, can_be) in [
        ("desk", false),
        (" ", false),
        ("loft", true),
        ("legion", true),
    ] {
        state.type_name(typed);
        assert_eq!(state.can_name(), can_be, "{typed:?}");
    }
    state.finish_naming();
    assert_eq!(
        last_computer_edit(&link),
        ComputerEdit::Rename {
            from: attic.clone(),
            to: computer("legion"),
        }
    );
    let asked = State::removal_asked(&known[1]);
    assert_eq!(
        asked.consequence,
        "Deleted, being only for it: \"single\".\nKept for the others it is for: \"both\".\n\
         outputs.toml is written now; there is no undoing it."
    );
    state.remove_computer(attic.clone());
    assert_eq!(
        last_computer_edit(&link),
        ComputerEdit::Remove {
            name: attic,
            profiles: ProfilesOfRemoved::Delete,
        }
    );
    state.edit_fields(|fields| fields.is_cycled = false);
    assert!(!state.can_rewrite_computers(), "a profile is changed");
}

#[test]
fn this_computer_is_called_what_is_typed_if_that_is_another_name() {
    let (mut state, link) = window_of_several_computers();
    state.list_computers();
    assert_eq!(state.typed_computer(), "legion");
    for typed in ["legion", "  "] {
        state.type_computer(typed);
        state.call_as_typed();
        assert!(link.sent.borrow().is_empty(), "{typed:?}");
    }
    state.type_computer("legion-office");
    state.call_as_typed();
    assert_eq!(
        last_computer_edit(&link),
        ComputerEdit::Call {
            name: computer("legion-office"),
        }
    );
    state.call_by_host_name();
    assert_eq!(last_computer_edit(&link), ComputerEdit::CallByHostName {});
}
