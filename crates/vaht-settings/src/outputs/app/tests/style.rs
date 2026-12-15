//! The Style tab: the style and options of the Default column and the
//! selected output's, and where a change goes.

use vaht_ipc::StyleOptionChoice;

use super::*;

/// Returns a window on the Style tab.
fn window_on_tab() -> (OutputsApp<FakeLink>, FakeLink) {
    let (mut app, link) = window_of(reading(&json!({})));
    app.tab = Tab::Style;
    (app, link)
}

/// Returns a `size` option, `small` by default, as vaht tells it.
fn size_option() -> StyleOptionChoice {
    StyleOptionChoice {
        name: "size".to_owned(),
        label: Some("Size".to_owned()),
        checkbox: None,
        group: None,
        default: "small".to_owned(),
        chosen: "small".to_owned(),
        choices: vec!["small".to_owned(), "large".to_owned()],
        groups: [].into(),
    }
}

/// Picks `choice` from the list labeled `list` in `column`.
fn pick(harness: &mut Harness<'_>, column: Column, list: &str, choice: &str) {
    in_column(harness, column, list).click();
    harness.run();
    harness.get_by_label(choice).click();
    harness.run();
}

#[test]
fn a_new_style_is_chosen_for_the_default_and_drops_the_last_ones_options() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Default");
    harness.get_by_label("HDMI-A-1");
    harness.get_by_label("Shows Default.");
    pick(&mut harness, Column::Default, "Style:", "light");
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Set {
                path: key("style"),
                value: json!("light"),
            },
            ConfigEdit::Unset {
                path: key("style_options"),
            },
        ]
    );
}

#[test]
fn the_colors_of_vahts_windows_are_chosen_with_the_look() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    pick(
        &mut harness,
        Column::Default,
        "Dialog colors (egui):",
        "Light",
    );
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("dialog_colors"),
            value: json!("light"),
        }]
    );
}

#[test]
fn choosing_the_colors_the_window_started_with_again_leaves_nothing_to_save() {
    let mut reading = reading(&json!({}));
    let written: Look = serde_json::from_value(json!({ "style": "dark" })).expect("a look");
    for profile in &mut reading.profiles {
        profile.fields.look = Some(written.clone());
    }
    let (mut app, _link) = window_of(reading);
    app.tab = Tab::Style;
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    pick(
        &mut harness,
        Column::Default,
        "Dialog colors (egui):",
        "Dark",
    );
    harness.get_by_label("Not saved: style");
    pick(
        &mut harness,
        Column::Default,
        "Dialog colors (egui):",
        "Match style",
    );
    assert!(harness.query_by_label("Not saved: style").is_none());
}

#[test]
fn the_default_styles_palettes_are_offered_for_the_colors_of_vahts_windows() {
    let (mut app, link) = window_on_tab();
    link.to_tell.borrow_mut().push_back(Update::StyleOptions(
        "default".to_owned(),
        Ok(vec![StyleOptionChoice {
            name: "palette".to_owned(),
            label: Some("Palette".to_owned()),
            default: "graphite".to_owned(),
            chosen: "graphite".to_owned(),
            choices: vec!["graphite".to_owned(), "crimson".to_owned()],
            ..size_option()
        }]),
    ));
    let mut harness = harness_of(&mut app);
    pick(
        &mut harness,
        Column::Default,
        "Dialog colors (egui):",
        "Palette: crimson",
    );
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("dialog_colors"),
            value: json!("palette:crimson"),
        }]
    );
}

#[test]
fn a_styles_options_are_asked_for_once_and_a_choice_of_one_is_sent() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    assert_eq!(
        harness
            .get_all_by_label("Reading the style's options...")
            .count(),
        2
    );
    let asked = link
        .sent
        .borrow()
        .iter()
        .filter(|command| **command == Command::StyleOptions("dark".to_owned()))
        .count();
    assert_eq!(asked, 1, "both columns show dark");
    link.to_tell.borrow_mut().push_back(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    harness.run();
    assert!(
        in_column(
            &harness,
            Column::Default,
            "Reset options to the style's own"
        )
        .accesskit_node()
        .is_disabled()
    );
    pick(&mut harness, Column::Default, "Size", "large");
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("style_options.size"),
            value: json!("large"),
        }]
    );
}

#[test]
fn an_output_is_given_a_style_of_its_own_and_marked_in_the_picture() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    assert!(
        harness.get_all_by_label("Own style").count() == 1,
        "the Default always has one"
    );
    harness.get_by_label("Own style").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("outputs.HDMI-A-1"),
            value: json!({ "style": "dark" }),
        }]
    );
    drop(harness);
    let mut told = reading(&json!({}));
    told.settings.current_look.outputs = [(
        "HDMI-A-1".to_owned(),
        serde_json::from_value(json!({ "style": "light" })).expect("a look"),
    )]
    .into();
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(told)));
    drop(harness_of(&mut app));
    let faces = app.faces();
    assert!(faces["HDMI-A-1"].has_own);
    assert!(!faces["DP-2"].has_own);
}

#[test]
fn a_profile_not_in_use_keeps_its_style_changes_until_it_is_saved() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    harness
        .get_by_label("Give \"single\" its own style")
        .click();
    harness.run();
    harness.get_by_label_contains("Profile \"single\" has its own style");
    pick(&mut harness, Column::Default, "Style:", "light");
    assert_eq!(edits_sent(&link), [], "kept by the window");
    harness.get_by_label("Not saved: style");
    harness.get_by_label("Save to \"single\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    let style = fields.look.as_ref().and_then(|look| look.style.as_deref());
    assert_eq!(style, Some("light"));
}

#[test]
fn a_styles_options_read_again_after_its_file_changed_are_shown_when_reloaded() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    let tell = |update: Update| link.to_tell.borrow_mut().push_back(update);
    tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    harness.run();
    link.sent.borrow_mut().clear();
    tell(Update::Reading(Box::new(reading(&json!({})))));
    harness.run();
    assert_eq!(
        *link.sent.borrow(),
        [Command::StyleOptions("dark".to_owned())],
        "asked again: the configuration may have changed"
    );
    tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    harness.run();
    assert!(
        harness.query_by_label("Reload options").is_none(),
        "the same"
    );
    let gap = StyleOptionChoice {
        name: "gap".to_owned(),
        label: Some("Gap".to_owned()),
        ..size_option()
    };
    tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option(), gap]),
    ));
    harness.run();
    assert_eq!(
        harness
            .get_all_by_label("The file of style dark changed.")
            .count(),
        2,
        "each column showing dark"
    );
    assert_eq!(harness.query_all_by_label("Gap").count(), 0, "not yet");
    in_column(&harness, Column::Default, "Reload options").click();
    harness.run();
    assert!(harness.query_by_label("Reload options").is_none());
    assert_eq!(harness.get_all_by_label("Gap").count(), 2, "both columns");
}

#[test]
fn the_columns_rows_line_up_whether_the_output_has_its_own_style_or_not() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    link.to_tell.borrow_mut().push_back(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    harness.run();
    let rows = [
        "Style:",
        "Reset options to the style's own",
        "General",
        "Size",
    ];
    assert_columns_line_up(&harness, &rows);
    drop(harness);
    let mut told = reading(&json!({}));
    told.settings.current_look.outputs = [(
        "HDMI-A-1".to_owned(),
        serde_json::from_value(json!({ "style": "dark" })).expect("a look"),
    )]
    .into();
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(told)));
    let harness = harness_of(&mut app);
    assert!(
        harness.query_by_label("Shows Default.").is_none(),
        "its own"
    );
    assert_columns_line_up(&harness, &rows);
}

#[test]
fn an_options_default_is_written_out_where_the_profile_writes_it_out() {
    let mut reading = reading(&json!({}));
    let written: Look =
        serde_json::from_value(json!({ "style_options": { "size": "small" } })).expect("a look");
    for profile in &mut reading.profiles {
        profile.fields.look = Some(written.clone());
    }
    let (mut app, link) = window_of(reading);
    app.tab = Tab::Style;
    link.to_tell.borrow_mut().push_back(Update::StyleOptions(
        "default".to_owned(),
        Ok(vec![StyleOptionChoice {
            chosen: "large".to_owned(),
            ..size_option()
        }]),
    ));
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    pick(&mut harness, Column::Default, "Size", "large");
    harness.get_by_label("Not saved: style");
    pick(&mut harness, Column::Default, "Size", "small");
    assert!(harness.query_by_label("Not saved: style").is_none());
}
