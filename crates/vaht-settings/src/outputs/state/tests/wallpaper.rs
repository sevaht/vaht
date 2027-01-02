//! The Wallpaper tab: which outputs have a wallpaper of their own, the one
//! edited, and where a change goes.

use vaht_ipc::{GradientDirection, WallpaperFit};

use super::*;

/// Returns a window on the Wallpaper tab, the settings' wallpapers as
/// `wallpaper` says.
fn window_on_tab(wallpaper: &Value) -> (State, FakeLink) {
    let (mut state, link) = window_of(reading(wallpaper));
    act(&mut state, |state| state.show_tab(Tab::Wallpaper));
    (state, link)
}

/// Returns workspace `number`.
fn workspace(number: usize) -> WorkspaceNumber {
    WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
}

#[test]
fn the_tab_says_where_a_change_goes() {
    let (state, _link) = window_on_tab(&json!({}));
    assert_eq!(
        state.target(Part::Wallpaper),
        Target::Shared("office".to_owned())
    );
    let listed = state.listed_scopes(&state.model().shown_wallpapers());
    assert_eq!(
        listed.scopes(),
        [everywhere(), on_output("HDMI-A-1"), on_output("DP-2")]
    );
}

#[test]
fn an_output_is_given_a_wallpaper_of_its_own_copying_the_shown() {
    let (mut state, link) = window_on_tab(&json!({ "image": "sky.png", "fit": "tile" }));
    let own = on_output("DP-2");
    assert_eq!(state.wallpaper_source(&own), WallpaperSource::Wider);
    assert_eq!(state.edited_wallpaper(), everywhere());
    assert_eq!(state.uses_of_wallpaper(), ["Default", "HDMI-A-1", "DP-2"]);
    act(&mut state, |state| {
        state.choose_wallpaper_source(&own, WallpaperSource::Own);
    });
    assert_eq!(state.wallpaper_source(&own), WallpaperSource::Own);
    assert_eq!(state.edited_wallpaper(), own, "its own is edited next");
    assert_eq!(state.uses_of_wallpaper(), ["DP-2"]);
    assert_eq!(
        edits_sent(&link),
        [set(
            "wallpaper.outputs.DP-2",
            json!({
                "background": { "solid": "#1a1a1a" },
                "image": "sky.png",
                "fit": "tile",
            })
        )]
    );
}

#[test]
fn an_output_made_as_the_default_has_its_own_wallpaper_taken_away() {
    let (mut state, link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "background": { "solid": "#102030" } } },
    }));
    act(&mut state, |state| {
        state.choose_wallpaper_source(&on_output("DP-2"), WallpaperSource::Wider);
    });
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.outputs.DP-2"),
        }]
    );
}

#[test]
fn a_workspace_is_chosen_from_the_list_and_given_its_own_wallpaper() {
    let (mut state, link) = window_on_tab(&json!({}));
    let titles: Vec<String> = state
        .workspace_choices(&std::collections::BTreeSet::new())
        .into_iter()
        .map(|choice| choice.title)
        .collect();
    assert_eq!(
        titles,
        [
            "All workspaces",
            "Workspace 1",
            "Workspace 2 (Games)",
            "Workspace 3"
        ]
    );
    act(&mut state, |state| {
        state.choose_workspace(Some(workspace(2)));
    });
    let listed = state.listed_scopes(&state.model().shown_wallpapers());
    let default = listed.scopes()[0].clone();
    assert_eq!(default.workspace, Some(workspace(2)));
    act(&mut state, |state| {
        state.choose_wallpaper_source(&default, WallpaperSource::Own);
    });
    let sent = edits_sent(&link);
    let [ConfigEdit::Set { path, .. }] = sent.as_slice() else {
        panic!("one edit: {sent:?}");
    };
    assert_eq!(path, &key("wallpaper.workspaces.2"));
}

#[test]
fn choosing_a_gradient_keeps_the_color_as_its_start() {
    let (mut state, link) = window_on_tab(&json!({ "background": { "solid": "#203040" } }));
    act(&mut state, |state| state.set_gradient(&everywhere(), true));
    assert_eq!(
        edits_sent(&link),
        [set(
            "wallpaper.background",
            json!({ "gradient": "vertical", "from": "#203040", "to": "#000000" })
        )]
    );
}

#[test]
fn a_gradients_direction_and_a_fit_are_chosen() {
    let (mut state, link) = window_on_tab(&json!({ "image": "sky.png" }));
    let from = Color::rgb(0x20, 0x30, 0x40);
    act(&mut state, |state| {
        state.set_background(
            &everywhere(),
            Background::Gradient {
                direction: GradientDirection::Horizontal,
                from,
                to: from,
            },
        );
    });
    act(&mut state, |state| {
        state.set_fit(&everywhere(), WallpaperFit::Center);
    });
    assert_eq!(
        edits_sent(&link),
        [
            set(
                "wallpaper.background",
                json!({ "gradient": "horizontal", "from": "#203040", "to": "#203040" })
            ),
            set("wallpaper.fit", json!("center")),
        ]
    );
}

#[test]
fn a_typed_path_is_sent_and_a_picked_one_is_written_from_home() {
    let (mut state, link) = window_on_tab(&json!({}));
    act(&mut state, |state| {
        state.type_image(&everywhere(), "~/Pictures/sky.png");
    });
    assert_eq!(
        edits_sent(&link),
        [set("wallpaper.image", json!("~/Pictures/sky.png"))]
    );
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home {
        link.sent.borrow_mut().clear();
        act(&mut state, |state| {
            state.pick_image(&everywhere(), &home.join(Path::new("sea.png")));
        });
        assert_eq!(
            edits_sent(&link),
            [set("wallpaper.image", json!("~/sea.png"))]
        );
    }
}

#[test]
fn clearing_the_image_takes_it_away() {
    let (mut state, link) = window_on_tab(&json!({ "image": "sky.png" }));
    act(&mut state, |state| state.clear_image(&everywhere()));
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("wallpaper.image"),
        }]
    );
}

#[test]
fn an_image_not_there_is_said_to_be_missing() {
    let (state, _link) = window_on_tab(&json!({ "image": "sky.png" }));
    let shown = state.wallpaper_of(&everywhere());
    assert!(state.is_image_missing(&shown), "/nonexistent/sky.png");
}

#[test]
fn the_settings_wallpapers_changed_are_saved_or_reverted() {
    let (mut state, link) = window_on_tab(&json!({}));
    assert_eq!(state.unsaved_list(), "");
    let mut changed = reading(&json!({}));
    changed.settings.is_wallpaper_unsaved = true;
    link.tell(Update::Reading(Box::new(changed)));
    act(&mut state, |_| {});
    assert_eq!(state.unsaved_list(), "wallpaper");
    act(&mut state, Outputs::save);
    assert!(link.sent.borrow().contains(&Command::SaveSettings));
    assert!(
        !link
            .sent
            .borrow()
            .iter()
            .any(|sent| matches!(sent, Command::Edit(_))),
        "the profile, not changed, is left alone"
    );
    act(&mut state, Outputs::revert);
    assert_eq!(link.sent.borrow().last(), Some(&Command::RevertSettings));
}

#[test]
fn a_profile_not_in_use_keeps_its_wallpaper_changes_until_it_is_saved() {
    let (mut state, link) = window_on_tab(&json!({ "background": { "solid": "#203040" } }));
    act(&mut state, |state| state.choose_profile(Some("single")));
    act(&mut state, |state| state.set_carried(Part::Wallpaper, true));
    assert_eq!(
        state.target(Part::Wallpaper),
        Target::Profile("single".to_owned())
    );
    act(&mut state, |state| state.set_gradient(&everywhere(), true));
    assert!(link.sent.borrow().is_empty(), "kept by the window");
    assert_eq!(state.unsaved_list(), "wallpaper");
    act(&mut state, Outputs::save);
    let ProfileEdit::Save {
        name,
        fields,
        layout,
    } = last_profile_edit(&link)
    else {
        panic!("a save");
    };
    assert_eq!(name, "single");
    assert_eq!(layout, ProfileLayout::Unchanged);
    let background = fields.wallpaper.as_ref().map(|wallpaper| {
        serde_json::to_value(wallpaper.background).expect("plain data always converts to JSON")
    });
    assert_eq!(
        background,
        Some(json!({ "gradient": "vertical", "from": "#203040", "to": "#000000" }))
    );
}

#[test]
fn other_scopes_with_their_own_are_listed_and_choosing_one_shows_it() {
    let (mut state, _link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "workspaces": { "2": { "image": "games.png" } } } },
    }));
    let wallpapers = state.model().shown_wallpapers();
    let others = state.listed_scopes(&wallpapers).also_set(&wallpapers);
    let dp_on_2 = Scope {
        output: Some("DP-2".to_owned()),
        workspace: Some(workspace(2)),
    };
    assert_eq!(others, std::slice::from_ref(&dp_on_2));
    act(&mut state, |state| state.show_scope(&dp_on_2));
    assert_eq!(state.edited_wallpaper(), dp_on_2);
    let wallpapers = state.model().shown_wallpapers();
    assert_eq!(state.listed_scopes(&wallpapers).also_set(&wallpapers), []);
    let shown = state.wallpaper_of(&dp_on_2);
    assert_eq!(shown.image.as_deref(), Some("games.png"));
}

#[test]
fn a_line_says_what_its_wallpaper_is_and_edits_it() {
    let (mut state, _link) = window_on_tab(&json!({
        "background": { "solid": "#203040" },
        "outputs": { "DP-2": { "image": "/pictures/sea.png" } },
    }));
    let own = on_output("DP-2");
    assert_eq!(state.wallpaper_title(&everywhere()), "#203040");
    assert_eq!(state.wallpaper_title(&own), "sea.png");
    act(&mut state, |state| state.edit_wallpaper_of(&own));
    assert_eq!(state.output(), Some("DP-2"));
    assert_eq!(state.edited_wallpaper(), own);
    act(&mut state, |state| state.edit_wallpaper_of(&everywhere()));
    assert_eq!(state.edited_wallpaper(), everywhere());
    // Selecting an output edits what that shows again.
    act(&mut state, |state| state.select_output("HDMI-A-1"));
    act(&mut state, |state| state.select_output("DP-2"));
    assert_eq!(state.edited_wallpaper(), own);
}

#[test]
fn an_output_with_its_own_wallpaper_is_marked_in_the_picture_on_its_tab() {
    let (mut state, _link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "image": "own.png" } },
    }));
    let has_own = |state: &State| -> Vec<bool> {
        state.faces().into_iter().map(|face| face.has_own).collect()
    };
    assert_eq!(has_own(&state), [false, true]);
    act(&mut state, |state| state.show_tab(Tab::Layout));
    assert_eq!(has_own(&state), [false, false], "only on the Wallpaper tab");
}

#[test]
fn reverting_the_settings_has_the_wallpapers_painted_again() {
    let mut changed = reading(&json!({}));
    changed.settings.is_wallpaper_unsaved = true;
    let (mut state, _link) = window_of(changed);
    let _ = state.take_thumbnail_news();
    act(&mut state, Outputs::revert);
    assert!(state.take_thumbnail_news().is_stale);
    assert!(!state.take_thumbnail_news().is_stale, "told once");
}

/// Returns a window on the Wallpaper tab whose output DP-2 has a display of its
/// own kind, the settings' wallpapers as `wallpaper` says.
fn window_with_a_dell(wallpaper: &Value) -> (State, FakeLink) {
    let mut told = reading(wallpaper);
    for output in &mut told.outputs {
        if output.connector == "DP-2" {
            "Dell Inc.".clone_into(&mut output.make);
            "E2416H".clone_into(&mut output.model);
        }
    }
    let (mut state, link) = window_of(told);
    act(&mut state, |state| state.show_tab(Tab::Wallpaper));
    (state, link)
}

/// Returns each line of the tab's list: whose it is, and what that is called.
fn lines(state: &State) -> Vec<(Scope, String)> {
    state
        .listed_scopes(&state.model().shown_wallpapers())
        .scopes()
        .iter()
        .map(|scope| {
            (
                scope.clone(),
                state.listed_title(scope, &state.model().shown_wallpapers()),
            )
        })
        .collect()
}

#[test]
fn an_output_is_given_its_own_wallpaper_by_what_its_display_is() {
    let (mut state, link) = window_with_a_dell(&json!({ "image": "sky.png" }));
    let (dell, title) = lines(&state).remove(2);
    assert_eq!(dell, on_output("Dell Inc. E2416H"));
    assert_eq!(title, "DP-2");
    act(&mut state, |state| {
        state.choose_wallpaper_source(&dell, WallpaperSource::Own);
    });
    assert_eq!(state.output(), Some("DP-2"), "its output is selected");
    assert_eq!(state.edited_wallpaper(), dell);
    assert_eq!(state.uses_of_wallpaper(), ["DP-2"]);
    let sent = edits_sent(&link);
    let [ConfigEdit::Set { path, .. }] = sent.as_slice() else {
        panic!("one edit: {sent:?}");
    };
    assert_eq!(path, &key("wallpaper.outputs.\"Dell Inc. E2416H\""));
    let marked: Vec<bool> = state.faces().iter().map(|face| face.has_own).collect();
    assert_eq!(marked, [false, true], "marked in the picture");
}

#[test]
fn a_wallpaper_given_by_connector_stays_so_and_wins() {
    let (state, _link) = window_with_a_dell(&json!({ "outputs": {
        "DP-2": { "image": "connector.png" },
        "Dell Inc. E2416H": { "image": "display.png" },
        "Acme TV": { "image": "tv.png" },
    } }));
    let titles: Vec<String> = lines(&state).into_iter().map(|(_, title)| title).collect();
    assert_eq!(
        titles,
        [
            "Default",
            "HDMI-A-1",
            "DP-2 (the connector)",
            "Acme TV (not connected)",
            "DP-2 (Dell Inc. E2416H)",
        ],
        "each can be seen and taken away"
    );
    assert_eq!(state.wallpaper_title(&on_output("DP-2")), "connector.png");
}

#[test]
fn an_output_is_given_its_own_wallpaper_by_its_connector_where_that_is_chosen() {
    let (mut state, link) = window_with_a_dell(&json!({ "outputs": {
        "Dell Inc. E2416H": { "image": "display.png" },
    } }));
    assert!(state.has_output_keys());
    act(&mut state, |state| {
        state.choose_output_key(OutputKey::Connector);
    });
    let by_connector = on_output("DP-2");
    let by_display = on_output("Dell Inc. E2416H");
    assert_eq!(
        lines(&state)[2..],
        [
            (by_connector.clone(), "DP-2".to_owned()),
            (by_display, "DP-2 (Dell Inc. E2416H)".to_owned()),
        ],
        "the display's can still be changed"
    );
    assert_eq!(state.wallpaper_title(&by_connector), "display.png");
    act(&mut state, |state| {
        state.choose_wallpaper_source(&by_connector, WallpaperSource::Own);
    });
    assert_eq!(state.edited_wallpaper(), by_connector);
    let sent = edits_sent(&link);
    let [ConfigEdit::Set { path, .. }] = sent.as_slice() else {
        panic!("one edit: {sent:?}");
    };
    assert_eq!(path, &key("wallpaper.outputs.DP-2"));
}

#[test]
fn displays_that_are_the_same_leave_nothing_to_choose_between() {
    let (state, _link) = window_on_tab(&json!({}));
    assert!(!state.has_output_keys(), "both are by connector");
}

#[test]
fn one_wallpaper_for_two_displays_that_are_the_same_is_called_so() {
    let (mut state, _link) = window_on_tab(&json!({ "outputs": {
        "Maker Model": { "image": "both.png" },
    } }));
    let both = on_output("Maker Model");
    assert_eq!(
        lines(&state).pop(),
        Some((both.clone(), "Every Maker Model".to_owned()))
    );
    let dell = on_output("DP-2");
    assert_eq!(state.wallpaper_title(&dell), "both.png");
    assert_eq!(
        state.wallpaper_sources(&dell)[0].title,
        "Same as every such display"
    );
    act(&mut state, |state| state.edit_wallpaper_of(&both));
    assert_eq!(state.edited_wallpaper(), both);
}

#[test]
fn an_output_not_connected_is_given_its_own_in_the_table_its_profile_names() {
    let mut told = reading(&json!({}));
    let mut profile = profile_with_one_missing("tv");
    profile.layout[1].table = "HDMI-A-9".to_owned();
    told.profiles.push(profile);
    let (mut state, _link) = window_of(told);
    act(&mut state, |state| state.choose_profile(Some("tv")));
    act(&mut state, |state| state.show_tab(Tab::Wallpaper));
    let (tv, title) = lines(&state).remove(2);
    assert_eq!(tv, on_output("HDMI-A-9"));
    assert_eq!(title, "HDMI-A-9 (not connected)");
}
