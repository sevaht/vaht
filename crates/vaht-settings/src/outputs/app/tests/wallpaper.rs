//! The Wallpaper tab: what it changes, and where the change goes.

use vaht_ipc::{ConfigEdit, ConfigPath};

use super::*;

/// Returns a window on the Wallpaper tab, the settings' wallpapers as
/// `wallpaper` says.
fn window_on_tab(wallpaper: &serde_json::Value) -> (OutputsApp<FakeLink>, FakeLink) {
    let (mut app, link) = window_of(reading(wallpaper));
    app.tab = Tab::Wallpaper;
    (app, link)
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
            | Command::UseSink(_)
            | Command::SaveSettings
            | Command::RevertSettings => None,
        })
        .flatten()
        .collect()
}

/// Returns the path written as `text`.
fn key(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("a key")
}

/// Has the wallpaper chosen for the output `name` alone.
fn choose_output(harness: &mut Harness<'_>, name: &str) {
    harness.get_by_label(&format!("Output {name}")).click();
    harness.run();
    harness.get_by_label(&format!("{name} only")).click();
    harness.run();
}

#[test]
fn the_tab_shows_what_can_be_changed_and_where_it_goes() {
    let (mut app, _link) = window_on_tab(&json!({}));
    let harness = harness_of(&mut app);
    harness.get_by_label("Background:");
    harness.get_by_label("Image:");
    harness.get_by_label("Browse...");
    harness.get_by_label_contains("Profile \"office\" shows the settings' wallpapers");
    harness.get_by_label("Give \"office\" its own wallpaper");
}

#[test]
fn an_output_is_given_a_wallpaper_of_its_own_copying_the_shown() {
    let (mut app, link) = window_on_tab(&json!({ "image": "sky.png", "fit": "tile" }));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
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
    let (mut app, link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "background": { "solid": "#102030" } } },
    }));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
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
    let (mut app, link) = window_on_tab(&json!({}));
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
    let (mut app, link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
    harness.get_by_label("Gradient").click();
    harness.run();
    assert_eq!(edits_sent(&link), [], "disabled");
}

#[test]
fn choosing_a_gradient_keeps_the_color_as_its_start() {
    let (mut app, link) = window_on_tab(&json!({ "background": { "solid": "#203040" } }));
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
    let (mut app, link) = window_on_tab(&json!({}));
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
    let (mut app, link) = window_on_tab(&json!({ "image": "sky.png" }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Clear").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.image"),
        }]
    );
    let (mut bare, _link) = window_on_tab(&json!({}));
    let harness = harness_of(&mut bare);
    assert!(harness.get_by_label("Clear").accesskit_node().is_disabled());
}

#[test]
fn the_settings_wallpapers_changed_are_saved_or_reverted() {
    let (mut app, link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    assert!(harness.query_by_label("Not saved: wallpaper").is_none());
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(Reading {
            has_general_changes: true,
            ..reading(&json!({}))
        })));
    harness.run();
    harness.get_by_label("Not saved: wallpaper");
    harness.get_by_label("Save to \"office\"").click();
    harness.run();
    assert!(link.sent.borrow().contains(&Command::SaveSettings));
    harness.get_by_label("Revert").click();
    harness.run();
    assert_eq!(link.sent.borrow().last(), Some(&Command::RevertSettings));
}

#[test]
fn a_profile_not_in_use_keeps_its_wallpaper_changes_until_it_is_saved() {
    let (mut app, link) = window_on_tab(&json!({ "background": { "solid": "#203040" } }));
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    harness
        .get_by_label("Give \"single\" its own wallpaper")
        .click();
    harness.run();
    harness.get_by_label_contains("Profile \"single\" has its own wallpapers");
    harness.get_by_label("Gradient").click();
    harness.run();
    assert!(link.sent.borrow().is_empty(), "kept by the window");
    harness.get_by_label("Not saved: wallpaper");
    harness.get_by_label("Save to \"single\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let [
        Command::Edit(ProfileEdit::Save {
            name,
            fields,
            layout,
        }),
    ] = sent.as_slice()
    else {
        panic!("one save: {sent:?}");
    };
    assert_eq!(name, "single");
    assert_eq!(*layout, ProfileLayout::Unchanged);
    let background = fields
        .wallpaper
        .as_ref()
        .map(|wallpaper| serde_json::to_value(wallpaper.background).expect("json"));
    assert_eq!(
        background,
        Some(json!({ "gradient": "vertical", "from": "#203040", "to": "#000000" }))
    );
}

#[test]
fn the_image_field_follows_the_wallpapers_read_after_it_is_first_drawn() {
    let link = FakeLink::default();
    let mut app = OutputsApp::new(link.clone(), egui::Context::default());
    app.tab = Tab::Wallpaper;
    let mut harness = harness_of(&mut app);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(reading(
            &json!({ "image": "sky.png" }),
        ))));
    harness.run();
    assert!(harness.query_all_by_value("sky.png").next().is_some());
}

#[test]
fn a_refused_change_is_shown() {
    let (mut app, link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Refused("no such workspace".to_owned()));
    harness.run();
    harness.get_by_label("no such workspace");
}
