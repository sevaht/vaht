use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;
use vaht_ipc::{
    ConfigEdit, ConfigPath, ModeDescription, OutputDescription, OutputTransform,
    WorkspaceDescription,
};

use super::*;

/// A line to a pretend vaht: what the window sends is kept, and what it is to
/// be told is handed over.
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

/// Returns a window told of two outputs and three workspaces, with the
/// wallpapers `wallpapers` say.
fn window(wallpapers: &serde_json::Value) -> (WallpaperApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    let workspaces = [(1, "1", true), (2, "Games", false), (3, "3", false)];
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(Reading {
            wallpapers: serde_json::from_value(wallpapers.clone()).expect("valid"),
            workspaces: workspaces
                .map(|(number, name, is_current)| WorkspaceDescription {
                    number,
                    name: name.to_owned(),
                    is_current,
                })
                .to_vec(),
            outputs: vec![output("HDMI-A-1", 0), output("DP-2", 1920)],
            directory: PathBuf::from("/nonexistent"),
            profile: None,
            has_changes: false,
        })));
    (
        WallpaperApp::new(link.clone(), egui::Context::default()),
        link,
    )
}

/// Returns a harness drawing `app` at the size of the window.
fn harness_of(app: &mut WallpaperApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .with_step_dt(1.0 / 60.0)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

/// Returns the edits the window sent, all of them.
fn edits_sent(link: &FakeLink) -> Vec<ConfigEdit> {
    link.sent
        .borrow()
        .iter()
        .filter_map(|command| match command {
            Command::Edit(edits) => Some(edits.clone()),
            Command::Reload
            | Command::Save
            | Command::Revert
            | Command::Run(_)
            | Command::EditProfile(_) => None,
        })
        .flatten()
        .collect()
}

/// Returns the path written as `text`.
fn key(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("a key")
}

#[test]
fn the_window_shows_each_output_that_is_on_with_what_it_can_change() {
    let (mut app, _link) = window(&json!({}));
    let harness = harness_of(&mut app);
    harness.get_by_label("Output HDMI-A-1");
    harness.get_by_label("Output DP-2");
    harness.get_by_label("Background:");
    harness.get_by_label("Image:");
    harness.get_by_label("Browse...");
}

#[test]
fn an_output_picked_in_the_picture_is_given_a_wallpaper_of_its_own_copying_the_shown() {
    let (mut app, link) = window(&json!({ "image": "sky.png", "fit": "tile" }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    harness.get_by_label("It shows the wallpaper of all outputs and workspaces.");
    harness.get_by_label("Own wallpaper for DP-2").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("wallpaper.outputs.DP-2"),
            value: json!({
                "background": { "solid": "#1a1a1a" },
                "image": "sky.png",
                "fit": "tile",
            }),
        }]
    );
}

#[test]
fn unticking_an_outputs_own_wallpaper_takes_it_away() {
    let (mut app, link) = window(&json!({
        "outputs": { "DP-2": { "background": { "solid": "#102030" } } },
    }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    harness.get_by_label("Own wallpaper for DP-2").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.outputs.DP-2"),
        }]
    );
}

#[test]
fn a_workspace_is_chosen_from_the_list_and_given_its_own_wallpaper() {
    let (mut app, link) = window(&json!({}));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("on").click();
    harness.run();
    harness.get_by_label("Workspace 2 (Games)").click();
    harness.run();
    harness
        .get_by_label("Own wallpaper for workspace 2")
        .click();
    harness.run();
    let sent = edits_sent(&link);
    let [ConfigEdit::Set { path, .. }] = sent.as_slice() else {
        panic!("one edit: {sent:?}");
    };
    assert_eq!(path, &key("wallpaper.workspaces.2"));
}

#[test]
fn what_is_shown_cannot_be_changed_until_the_scope_has_a_wallpaper_of_its_own() {
    let (mut app, link) = window(&json!({}));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Output DP-2").click();
    harness.run();
    harness.get_by_label("Gradient").click();
    harness.run();
    assert_eq!(edits_sent(&link), [], "disabled");
}

#[test]
fn choosing_a_gradient_keeps_the_color_as_its_start() {
    let (mut app, link) = window(&json!({ "background": { "solid": "#203040" } }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Gradient").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("wallpaper.background"),
            value: json!({ "gradient": "vertical", "from": "#203040", "to": "#000000" }),
        }]
    );
}

#[test]
fn a_typed_or_pasted_path_is_sent_when_the_field_is_left() {
    let (mut app, link) = window(&json!({}));
    let mut harness = harness_of(&mut app);
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Image:")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Image:")
        .type_text("~/Pictures/sky.png");
    harness.run();
    assert_eq!(edits_sent(&link), [], "not yet");
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("wallpaper.image"),
            value: json!("~/Pictures/sky.png"),
        }]
    );
}

#[test]
fn clearing_the_image_takes_it_away_and_the_fit_waits_for_one() {
    let (mut app, link) = window(&json!({ "image": "sky.png" }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Clear").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.image"),
        }]
    );
    let (mut bare, _link) = window(&json!({}));
    let harness = harness_of(&mut bare);
    assert!(harness.get_by_label("Clear").accesskit_node().is_disabled());
}

#[test]
fn saving_and_reverting_wait_for_changes_and_a_profiles_wallpapers_are_said() {
    let (mut app, link) = window(&json!({}));
    let mut harness = harness_of(&mut app);
    assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(Reading {
            has_changes: true,
            profile: Some("tv".to_owned()),
            outputs: vec![output("HDMI-A-1", 0)],
            directory: PathBuf::from("/nonexistent"),
            ..Reading::default()
        })));
    harness.run();
    harness.get_by_label_contains("The output profile \"tv\" sets the wallpapers");
    harness.get_by_label("Save").click();
    harness.run();
    assert!(link.sent.borrow().contains(&Command::Save));
}

#[test]
fn a_refused_change_and_a_lost_line_are_shown() {
    let (mut app, link) = window(&json!({}));
    let mut harness = harness_of(&mut app);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Refused("no such workspace".to_owned()));
    harness.run();
    harness.get_by_label("no such workspace");
    link.to_tell
        .borrow_mut()
        .push_back(Update::Disconnected("vaht ended".to_owned()));
    harness.run();
    harness.get_by_label("vaht cannot be reached");
}

#[test]
fn the_wallpapers_shown_are_saved_into_the_profile_in_use() {
    let (mut app, link) = window(&json!({ "background": { "solid": "#ff0000" } }));
    let mut harness = harness_of(&mut app);
    assert!(
        harness.query_by_label("Save into profile \"tv\"").is_none(),
        "no profile sets the wallpapers"
    );
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(Reading {
            wallpapers: serde_json::from_value(json!({ "background": { "solid": "#ff0000" } }))
                .expect("valid"),
            profile: Some("tv".to_owned()),
            outputs: vec![output("HDMI-A-1", 0)],
            ..Reading::default()
        })));
    harness.run();
    harness.get_by_label("Save into profile \"tv\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let [Command::EditProfile(ProfileEdit::SetWallpaper { name, wallpaper })] = sent.as_slice()
    else {
        panic!("one edit of a profile: {sent:?}");
    };
    assert_eq!(name, "tv");
    assert_eq!(
        serde_json::to_value(wallpaper).expect("json"),
        serde_json::to_value::<vaht_ipc::Wallpapers>(
            serde_json::from_value(json!({ "background": { "solid": "#ff0000" } })).expect("v")
        )
        .expect("json")
    );
}
