//! The Wallpaper tab: what it changes, in the Default column and the selected
//! output's, and where the change goes.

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

/// The two columns of the tab.
#[derive(Debug, Clone, Copy)]
enum Column {
    /// Every output's.
    Default,
    /// The selected output's.
    Output,
}

/// Returns the control labeled `label` in `column`.
fn in_column<'tree>(
    harness: &'tree Harness<'_>,
    column: Column,
    label: &'tree str,
) -> egui_kittest::Node<'tree> {
    let index = match column {
        Column::Default => 0,
        Column::Output => 1,
    };
    harness
        .get_all_by_label(label)
        .nth(index)
        .unwrap_or_else(|| panic!("{label} in the {column:?} column"))
}

/// Has the output `name` selected.
fn choose_output(harness: &mut Harness<'_>, name: &str) {
    harness.get_by_label(&format!("Output {name}")).click();
    harness.run();
}

#[test]
fn the_tab_shows_what_can_be_changed_and_where_it_goes() {
    let (mut app, _link) = window_on_tab(&json!({}));
    let harness = harness_of(&mut app);
    harness.get_by_label("Default");
    harness.get_by_label("HDMI-A-1");
    assert_eq!(harness.get_all_by_label("Background:").count(), 2);
    assert_eq!(harness.get_all_by_label("Browse...").count(), 2);
    harness.get_by_label_contains("Profile \"office\" shows the settings' wallpapers");
    harness.get_by_label("Give \"office\" its own wallpaper");
}

#[test]
fn an_output_is_given_a_wallpaper_of_its_own_copying_the_shown() {
    let (mut app, link) = window_on_tab(&json!({ "image": "sky.png", "fit": "tile" }));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
    harness.get_by_label("DP-2");
    harness.get_by_label("Shows Default.");
    harness.get_by_label("Own wallpaper").click();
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
    assert!(harness.query_by_label("Shows Default.").is_none());
    harness.get_by_label("Own wallpaper").click();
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
    harness.get_by_label("Workspace:").click();
    harness.run();
    harness.get_by_label("Workspace 2 (Games)").click();
    harness.run();
    harness.get_by_label("Default on workspace 2");
    harness.get_by_label("HDMI-A-1 on workspace 2");
    in_column(&harness, Column::Default, "Own wallpaper").click();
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
    in_column(&harness, Column::Output, "Gradient").click();
    harness.run();
    assert_eq!(edits_sent(&link), [], "disabled");
}

#[test]
fn choosing_a_gradient_keeps_the_color_as_its_start() {
    let (mut app, link) = window_on_tab(&json!({ "background": { "solid": "#203040" } }));
    let mut harness = harness_of(&mut app);
    in_column(&harness, Column::Default, "Gradient").click();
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
    // The Default's image, the first of the two.
    let image = |harness: &Harness<'_>| {
        harness
            .get_all_by_role_and_label(egui::accesskit::Role::TextInput, "Image:")
            .next()
            .expect("the Default's image")
            .accesskit_node()
            .id()
    };
    let field = image(&harness);
    harness.get_by(|node| node.id() == field).click();
    harness.run();
    harness
        .get_by(|node| node.id() == field)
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
    in_column(&harness, Column::Default, "Clear").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.image"),
        }]
    );
    let (mut bare, _link) = window_on_tab(&json!({}));
    let harness = harness_of(&mut bare);
    assert!(
        in_column(&harness, Column::Default, "Clear")
            .accesskit_node()
            .is_disabled()
    );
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
    in_column(&harness, Column::Default, "Gradient").click();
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

#[test]
fn other_scopes_with_their_own_are_listed_and_clicking_one_shows_it() {
    let (mut app, _link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "workspaces": { "2": { "image": "games.png" } } } },
    }));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Also set:");
    harness.get_by_label("DP-2 on workspace 2").click();
    harness.run();
    harness.get_by_label("Default on workspace 2");
    assert_eq!(
        harness.get_all_by_label("DP-2 on workspace 2").count(),
        1,
        "the column's heading, no longer among the others"
    );
    assert!(harness.query_by_label("Also set:").is_none());
    assert!(harness.query_all_by_value("games.png").next().is_some());
}

#[test]
fn an_output_with_its_own_wallpaper_is_marked_in_the_picture() {
    let (mut app, _link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "image": "own.png" } },
    }));
    // Drawn once, to read what vaht says.
    drop(harness_of(&mut app));
    let has_own = |app: &mut OutputsApp<FakeLink>| {
        let mut faces = app.faces();
        let mut own = |name: &str| faces.remove(name).is_some_and(|face| face.has_own);
        (own("HDMI-A-1"), own("DP-2"))
    };
    assert_eq!(has_own(&mut app), (false, true));
    app.tab = Tab::Output;
    assert_eq!(
        has_own(&mut app),
        (false, false),
        "only on the Wallpaper tab"
    );
}
