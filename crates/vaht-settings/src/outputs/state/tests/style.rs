//! The Style tab: the style and options of the Default column and the
//! selected output's, and where a change goes.

use vaht_ipc::{DialogTheme, StyleOptionChoice, StyleOptionKind};
use vaht_settings_model::outputs::look_changes::LookChange;

use super::*;

/// Returns a window on the Style tab, told `more` after what vaht says.
fn window_on_tab(more: impl IntoIterator<Item = Update>) -> (State, FakeLink) {
    window_reading(reading(&json!({})), more)
}

/// Returns a window on the Style tab told `told`, then `more`.
fn window_reading(told: Reading, more: impl IntoIterator<Item = Update>) -> (State, FakeLink) {
    let (mut state, link) = window_told(told, more);
    act(&mut state, |state| state.show_tab(Tab::Style));
    link.sent.borrow_mut().clear();
    (state, link)
}

/// Returns a `size` option, `small` by default, as vaht tells it.
fn size_option() -> StyleOptionChoice {
    StyleOptionChoice {
        name: "size".to_owned(),
        kind: StyleOptionKind::Listed,
        label: Some("Size".to_owned()),
        checkbox: None,
        group: None,
        default: "small".to_owned(),
        chosen: "small".to_owned(),
        choices: vec!["small".to_owned(), "large".to_owned()],
        groups: [].into(),
    }
}

/// Returns the options `scope`'s style has, as the tab shows them.
fn options(state: &State, scope: &Scope) -> StyleOptions {
    state.style_options(scope)
}

/// Chooses `choice` of the option `name` in `scope`'s column.
fn choose(state: &mut State, scope: &Scope, name: &str, choice: Option<&str>) {
    let StyleOptions::Read(read) = options(state, scope) else {
        panic!("the options are read");
    };
    let option = read
        .into_iter()
        .find(|shown| shown.option.name == name)
        .expect("the option");
    act(state, |state| state.choose_option(scope, &option, choice));
}

/// The GTK themes the tests' machine has installed.
const INSTALLED: [&str; 3] = ["Adwaita", "HighContrast", "Orchis"];

/// Returns the titles of the GTK themes offered for vaht's windows in
/// `scope`'s column, of [`INSTALLED`].
fn themes_offered(state: &State, scope: &Scope) -> Vec<String> {
    let installed = INSTALLED.map(str::to_owned);
    state
        .dialog_themes_offered(scope, &installed)
        .into_iter()
        .map(|theme| {
            theme
                .as_ref()
                .map_or("Match default", DialogTheme::title)
                .to_owned()
        })
        .collect()
}

/// Returns the GTK theme named `name`.
fn named(name: &str) -> DialogTheme {
    DialogTheme::Named(name.into())
}

#[test]
fn a_new_style_is_chosen_for_the_default_and_drops_the_last_ones_options() {
    let (mut state, link) = window_on_tab([]);
    assert_eq!(
        state.look_column(&on_output("HDMI-A-1")).0,
        vaht_settings_model::outputs::scoped::ColumnState::FallsBack(everywhere())
    );
    act(&mut state, |state| {
        state.change_look(&everywhere(), LookChange::Style("light".to_owned()));
    });
    assert_eq!(
        edits_sent(&link),
        [
            set("style", json!("light")),
            ConfigEdit::Unset {
                path: key("style_options"),
            },
        ]
    );
}

#[test]
fn the_theme_of_vahts_windows_is_chosen_with_the_look_from_those_installed() {
    let (mut state, link) = window_on_tab([]);
    assert_eq!(
        themes_offered(&state, &everywhere()),
        ["Match system", "Adwaita", "HighContrast", "Orchis"]
    );
    assert_eq!(
        themes_offered(&state, &on_output("HDMI-A-1"))[..2],
        ["Match default", "Match system"]
    );
    act(&mut state, |state| {
        state.change_look(
            &everywhere(),
            LookChange::DialogTheme(Some(named("Orchis"))),
        );
    });
    assert_eq!(edits_sent(&link), [set("dialog_theme", json!("Orchis"))]);
}

#[test]
fn choosing_the_theme_the_window_started_with_again_leaves_nothing_to_save() {
    let mut told = reading(&json!({}));
    let written: Look = serde_json::from_value(json!({ "style": "dark" }))
        .expect("the test's JSON has the type's shape");
    for profile in &mut told.profiles {
        profile.fields.look = Some(written.clone());
    }
    let (mut state, _link) = window_reading(told, []);
    act(&mut state, |state| state.choose_profile(Some("single")));
    act(&mut state, |state| {
        state.change_look(
            &everywhere(),
            LookChange::DialogTheme(Some(named("Adwaita"))),
        );
    });
    assert_eq!(state.unsaved_list(), "style");
    act(&mut state, |state| {
        state.change_look(
            &everywhere(),
            LookChange::DialogTheme(Some(DialogTheme::MatchSystem)),
        );
    });
    assert_eq!(state.unsaved_list(), "");
}

#[test]
fn a_theme_named_that_is_not_installed_is_offered_as_the_choice() {
    let mut told = reading(&json!({}));
    let written: Look = serde_json::from_value(json!({ "dialog_theme": "Removed" }))
        .expect("the test's JSON has the type's shape");
    for profile in &mut told.profiles {
        profile.fields.look = Some(written.clone());
    }
    let (mut state, _link) = window_reading(told, []);
    act(&mut state, |state| state.choose_profile(Some("single")));
    let offered = themes_offered(&state, &everywhere());
    assert_eq!(offered.last().map(String::as_str), Some("Removed"));
    assert_eq!(
        offered.iter().filter(|title| *title == "Removed").count(),
        1
    );
}

#[test]
fn a_styles_options_are_asked_for_once_and_a_choice_of_one_is_sent() {
    let link = FakeLink::default();
    link.tell(Update::Reading(Box::new(reading(&json!({})))));
    let mut state = Outputs::new(link.clone());
    act(&mut state, |state| state.show_tab(Tab::Style));
    act(&mut state, |_| {});
    assert_eq!(options(&state, &everywhere()), StyleOptions::Reading);
    let asked = link
        .sent
        .borrow()
        .iter()
        .filter(|command| **command == Command::StyleOptions("dark".to_owned()))
        .count();
    assert_eq!(asked, 1, "both columns show dark");
    link.tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    link.sent.borrow_mut().clear();
    act(&mut state, |_| {});
    choose(&mut state, &everywhere(), "size", Some("large"));
    assert_eq!(
        edits_sent(&link),
        [set("style_options.size", json!("large"))]
    );
}

#[test]
fn an_outputs_own_look_matches_the_default_in_each_option_until_it_is_chosen() {
    let mut told = reading(&json!({}));
    told.settings.current_look = serde_json::from_value(json!({
        "style": "dark",
        "style_options": { "size": "large" },
        "outputs": { "HDMI-A-1": { "style": "dark" } },
    }))
    .expect("the test's JSON has the type's shape");
    let (mut state, link) = window_reading(
        told,
        [Update::StyleOptions(
            "dark".to_owned(),
            Ok(vec![size_option()]),
        )],
    );
    let own = on_output("HDMI-A-1");
    let StyleOptions::Read(read) = options(&state, &own) else {
        panic!("the options are read");
    };
    assert_eq!(read[0].option.chosen, "large", "the Default's");
    assert_eq!(read[0].own_choice(), None);
    choose(&mut state, &own, "size", None);
    assert_eq!(edits_sent(&link), [], "it matches already");
    // The style's default is another choice than matching.
    choose(&mut state, &own, "size", Some("small"));
    let size = "outputs.HDMI-A-1.style_options.size";
    assert_eq!(edits_sent(&link), [set(size, json!("small"))]);
    link.sent.borrow_mut().clear();
    choose(&mut state, &own, "size", None);
    assert_eq!(edits_sent(&link), [ConfigEdit::Unset { path: key(size) }]);
}

#[test]
fn a_style_that_cannot_be_read_says_why() {
    let (state, _link) = window_on_tab([Update::StyleOptions(
        "dark".to_owned(),
        Err("no such style".to_owned()),
    )]);
    assert_eq!(
        options(&state, &everywhere()),
        StyleOptions::Unreadable("no such style".to_owned())
    );
}

#[test]
fn an_output_is_given_a_style_of_its_own_and_marked_in_the_picture() {
    let (mut state, link) = window_on_tab([]);
    act(&mut state, |state| {
        state.set_look_own(&on_output("HDMI-A-1"), true);
    });
    assert_eq!(
        edits_sent(&link),
        [set("outputs.HDMI-A-1.style", json!("dark"))]
    );
    let mut told = reading(&json!({}));
    told.settings.current_look.outputs = [(
        "HDMI-A-1".to_owned(),
        serde_json::from_value(json!({ "style": "light" }))
            .expect("the test's JSON has the type's shape"),
    )]
    .into();
    link.tell(Update::Reading(Box::new(told)));
    act(&mut state, |_| {});
    let has_own: Vec<bool> = state.faces().into_iter().map(|face| face.has_own).collect();
    assert_eq!(has_own, [true, false]);
}

#[test]
fn a_profile_not_in_use_keeps_its_style_changes_until_it_is_saved() {
    let (mut state, link) = window_on_tab([]);
    act(&mut state, |state| state.choose_profile(Some("single")));
    act(&mut state, |state| state.set_carried(Part::Style, true));
    assert_eq!(
        state.target(Part::Style),
        Target::Profile("single".to_owned())
    );
    act(&mut state, |state| {
        state.change_look(&everywhere(), LookChange::Style("light".to_owned()));
    });
    assert_eq!(edits_sent(&link), [], "kept by the window");
    assert_eq!(state.unsaved_list(), "style");
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    let style = fields.look.as_ref().and_then(|look| look.style.as_deref());
    assert_eq!(style, Some("light"));
}

#[test]
fn a_styles_options_read_again_after_its_file_changed_are_shown_when_reloaded() {
    let (mut state, link) = window_on_tab([Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    )]);
    link.tell(Update::Reading(Box::new(reading(&json!({})))));
    act(&mut state, |_| {});
    assert_eq!(
        *link.sent.borrow(),
        [Command::StyleOptions("dark".to_owned())],
        "asked again: the configuration may have changed"
    );
    link.tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option()]),
    ));
    act(&mut state, |_| {});
    let (_, shown) = state.look_column(&everywhere());
    assert!(!state.has_newer_options(&shown), "the same");
    let gap = StyleOptionChoice {
        name: "gap".to_owned(),
        label: Some("Gap".to_owned()),
        ..size_option()
    };
    link.tell(Update::StyleOptions(
        "dark".to_owned(),
        Ok(vec![size_option(), gap]),
    ));
    act(&mut state, |_| {});
    assert!(state.has_newer_options(&shown));
    let count = |state: &State| match options(state, &everywhere()) {
        StyleOptions::Read(read) => read.len(),
        StyleOptions::Reading | StyleOptions::Unreadable(_) => 0,
    };
    assert_eq!(count(&state), 1, "not yet");
    act(&mut state, |state| state.show_newer_options(&shown));
    assert!(!state.has_newer_options(&shown));
    assert_eq!(count(&state), 2);
}

#[test]
fn an_options_default_is_written_out_where_the_profile_writes_it_out() {
    let mut told = reading(&json!({}));
    let written: Look = serde_json::from_value(json!({ "style_options": { "size": "small" } }))
        .expect("the test's JSON has the type's shape");
    for profile in &mut told.profiles {
        profile.fields.look = Some(written.clone());
    }
    let (mut state, _link) = window_reading(
        told,
        [Update::StyleOptions(
            "default".to_owned(),
            Ok(vec![StyleOptionChoice {
                chosen: "large".to_owned(),
                ..size_option()
            }]),
        )],
    );
    act(&mut state, |state| state.choose_profile(Some("single")));
    choose(&mut state, &everywhere(), "size", Some("large"));
    assert_eq!(state.unsaved_list(), "style");
    choose(&mut state, &everywhere(), "size", Some("small"));
    assert_eq!(state.unsaved_list(), "");
}
