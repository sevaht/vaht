//! The Style tab: the style variants the Default column and the selected
//! output's show, the one edited, and where a change goes.

use vaht_ipc::{DialogTheme, StyleOptionChoice, StyleOptionKind, StyleVariantEdit};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::style_variant_changes::StyleVariantChange;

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

/// Chooses `choice` of the option `name` in the variant edited.
fn choose(state: &mut State, name: &str, choice: Option<&str>) {
    let StyleOptions::Read(read) = state.style_options() else {
        panic!("the options are read");
    };
    let option = read
        .into_iter()
        .find(|shown| shown.option.name == name)
        .expect("the option");
    act(state, |state| state.choose_option(&option, choice));
}

/// Gives the name being typed as `name`.
fn give_name(state: &mut State, name: &str) {
    act(state, |state| state.type_name(name));
    act(state, Outputs::finish_naming);
}

/// The GTK themes the tests' machine has installed.
const INSTALLED: [&str; 3] = ["Adwaita", "HighContrast", "Orchis"];

/// Returns the titles of the GTK themes offered for vaht's windows in the
/// variant edited, of [`INSTALLED`].
fn themes_offered(state: &State) -> Vec<String> {
    let installed = INSTALLED.map(str::to_owned);
    state
        .dialog_themes_offered(&installed)
        .into_iter()
        .map(|theme| {
            theme
                .as_ref()
                .map_or("Match", DialogTheme::title)
                .to_owned()
        })
        .collect()
}

/// Returns the variant `name` of the style `dark`.
fn dark(name: &str) -> StyleVariantName {
    StyleVariantName::named("dark", name)
}

/// Returns what vaht says with the look of the settings `look`, and `dark`
/// having the variants `night`, and `dusk` based on it.
fn with_variants(look: &Value) -> Reading {
    let mut told = reading(&json!({}));
    let look: Look =
        serde_json::from_value(look.clone()).expect("the test's JSON has the type's shape");
    told.settings.current_look = look.clone();
    told.settings.general_look = look;
    told.settings.style_variants.all = serde_json::from_value(json!({
        "dark": {
            "night": { "style_options": { "size": "large" } },
            "dusk": { "based_on": "night" },
        },
    }))
    .expect("the test's JSON has the type's shape");
    told
}

/// Returns that vaht said `dark` has the option `size`.
fn dark_options() -> Update {
    Update::StyleOptions("dark".to_owned(), Ok(vec![size_option()]))
}

#[test]
fn a_variant_is_assigned_to_the_default_and_to_an_output_until_it_matches_again() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, link) = window_reading(with_variants(&look), []);
    let own = on_output("HDMI-A-1");
    assert_eq!(
        state.look_column(&own),
        ColumnState::FallsBack(everywhere())
    );
    let light = StyleVariantName::built_in("light");
    act(&mut state, |state| {
        state.assign_variant(&everywhere(), Some(&light));
    });
    assert_eq!(
        edits_sent(&link),
        [
            set("style", json!("light")),
            ConfigEdit::Unset {
                path: key("style_variant"),
            },
        ]
    );
    link.sent.borrow_mut().clear();
    act(&mut state, |state| {
        state.assign_variant(&own, Some(&dark("night")));
    });
    assert_eq!(state.look_column(&own), ColumnState::Own);
    assert_eq!(state.assigned_variant(&own), Some(dark("night")));
    assert_eq!(
        edits_sent(&link),
        [
            set("outputs.HDMI-A-1.style", json!("dark")),
            set("outputs.HDMI-A-1.style_variant", json!("night")),
        ]
    );
    link.sent.borrow_mut().clear();
    act(&mut state, |state| state.assign_variant(&own, None));
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("outputs.HDMI-A-1")
        }]
    );
    assert_eq!(state.assigned_variant(&own), None);
}

#[test]
fn the_theme_of_vahts_windows_is_the_variants_from_those_installed() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, link) = window_reading(with_variants(&look), []);
    assert_eq!(
        themes_offered(&state),
        ["Match system", "Adwaita", "HighContrast", "Orchis"]
    );
    act(&mut state, |state| {
        state.change_variant(StyleVariantChange::DialogTheme(Some(DialogTheme::Named(
            "Orchis".into(),
        ))));
    });
    let written = "style_variants.dark.night.dialog_theme";
    assert_eq!(edits_sent(&link), [set(written, json!("Orchis"))]);
    // One based on another can match it.
    act(&mut state, |state| state.edit_variant(dark("dusk")));
    assert_eq!(themes_offered(&state)[..2], ["Match", "Match system"]);
    assert_eq!(state.match_title().as_deref(), Some("Match night"));
    assert_eq!(state.dialog_theme_shown(), None);
}

#[test]
fn a_theme_named_that_is_not_installed_is_offered_as_the_choice() {
    let mut told = with_variants(&json!({ "style": "dark", "style_variant": "night" }));
    told.settings.style_variants.all = serde_json::from_value(json!({
        "dark": { "night": { "dialog_theme": "Removed" } },
    }))
    .expect("the test's JSON has the type's shape");
    let (state, _link) = window_reading(told, []);
    let offered = themes_offered(&state);
    assert_eq!(offered.last().map(String::as_str), Some("Removed"));
    assert_eq!(
        offered.iter().filter(|title| *title == "Removed").count(),
        1
    );
}

#[test]
fn a_styles_options_are_asked_for_once_and_a_choice_of_one_is_sent() {
    let link = FakeLink::default();
    let look = json!({ "style": "dark", "style_variant": "night" });
    link.tell(Update::Reading(Box::new(with_variants(&look))));
    let mut state = Outputs::new(link.clone());
    act(&mut state, |state| state.show_tab(Tab::Style));
    act(&mut state, |_| {});
    assert_eq!(state.style_options(), StyleOptions::Reading);
    let asked = link
        .sent
        .borrow()
        .iter()
        .filter(|command| **command == Command::StyleOptions("dark".to_owned()))
        .count();
    assert_eq!(asked, 1);
    link.tell(dark_options());
    link.sent.borrow_mut().clear();
    act(&mut state, |_| {});
    // The style's default says nothing where nothing else does.
    choose(&mut state, "size", Some("small"));
    let size = "style_variants.dark.night.style_options.size";
    assert_eq!(edits_sent(&link), [ConfigEdit::Unset { path: key(size) }]);
    link.sent.borrow_mut().clear();
    choose(&mut state, "size", Some("large"));
    assert_eq!(edits_sent(&link), [set(size, json!("large"))]);
}

#[test]
fn a_variant_matches_what_it_is_based_on_in_each_option_until_it_is_chosen() {
    let look = json!({ "style": "dark", "style_variant": "dusk" });
    let (mut state, link) = window_reading(with_variants(&look), [dark_options()]);
    let StyleOptions::Read(read) = state.style_options() else {
        panic!("the options are read");
    };
    assert_eq!(read[0].option.chosen, "large", "that of night");
    assert_eq!(read[0].own_choice(), None);
    choose(&mut state, "size", None);
    assert_eq!(edits_sent(&link), [], "it matches already");
    // The style's default is another choice than matching.
    choose(&mut state, "size", Some("small"));
    let size = "style_variants.dark.dusk.style_options.size";
    assert_eq!(edits_sent(&link), [set(size, json!("small"))]);
    link.sent.borrow_mut().clear();
    choose(&mut state, "size", None);
    assert_eq!(edits_sent(&link), [ConfigEdit::Unset { path: key(size) }]);
}

#[test]
fn changing_a_style_as_it_comes_asks_for_the_name_of_a_new_variant_with_the_change() {
    let look = json!({ "style": "dark" });
    let (mut state, link) = window_reading(with_variants(&look), [dark_options()]);
    assert_eq!(state.output(), Some("HDMI-A-1"));
    choose(&mut state, "size", Some("large"));
    assert_eq!(edits_sent(&link), [], "not until it has a name");
    assert_eq!(state.naming().map(Naming::name), Some("custom"));
    for (name, can) in [("night", false), ("", false), ("red tint", true)] {
        act(&mut state, |state| state.type_name(name));
        assert_eq!(state.can_name(), can, "{name:?}");
    }
    act(&mut state, Outputs::finish_naming);
    assert!(state.naming().is_none());
    let tinted = dark("red tint");
    // The output matches Default, so the new one is every output's.
    assert_eq!(state.assigned_variant(&everywhere()), Some(tinted.clone()));
    assert_eq!(state.assigned_variant(&on_output("HDMI-A-1")), None);
    assert_eq!(state.edited_variant(), tinted);
    assert!(state.unsaved_list().contains("style variants"));
    let StyleOptions::Read(read) = state.style_options() else {
        panic!("the options are read");
    };
    assert_eq!(read[0].option.chosen, "large");
    // One nothing selected shows is changed without being shown.
    act(&mut state, |state| {
        state.edit_variant(StyleVariantName::built_in("dark"));
    });
    choose(&mut state, "size", Some("large"));
    give_name(&mut state, "spare");
    assert_eq!(state.assigned_variant(&everywhere()), Some(tinted));
    assert_eq!(state.uses_of_edited(), [""; 0]);
}

#[test]
fn a_new_variant_is_based_on_what_its_column_shows_and_shown_there() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, _link) = window_reading(with_variants(&look), []);
    let own = on_output("HDMI-A-1");
    act(&mut state, |state| state.start_new_style_variant(&own));
    give_name(&mut state, " crimson ");
    assert_eq!(state.assigned_variant(&own), Some(dark("crimson")));
    assert_eq!(state.edited_variant(), dark("crimson"));
    assert_eq!(state.base_of_edited(), Some(dark("night")));
    let bases: Vec<String> = state
        .bases_offered()
        .into_iter()
        .map(|offered| offered.title)
        .collect();
    assert_eq!(bases, ["dark", "dark (dusk)", "dark (night)"]);
    act(&mut state, |state| state.edit_variant(dark("night")));
    let bases: Vec<Option<StyleVariantName>> = state
        .bases_offered()
        .into_iter()
        .map(|offered| offered.variant)
        .collect();
    assert_eq!(
        bases,
        [Some(StyleVariantName::built_in("dark"))],
        "the others are based on it"
    );
}

#[test]
fn the_variant_edited_is_the_selected_outputs_until_another_is_chosen() {
    let look = json!({
        "style": "dark",
        "outputs": { "HDMI-A-1": { "style": "dark", "style_variant": "night" } },
    });
    let (mut state, _link) = window_reading(with_variants(&look), []);
    assert_eq!(state.edited_variant(), dark("night"));
    assert_eq!(state.uses_of_edited(), ["HDMI-A-1", "dark (dusk)"]);
    act(&mut state, |state| state.edit_variant(dark("dusk")));
    assert_eq!(state.edited_variant(), dark("dusk"));
    act(&mut state, |state| state.select_output("DP-2"));
    assert_eq!(state.edited_variant(), StyleVariantName::built_in("dark"));
}

#[test]
fn a_style_that_cannot_be_read_says_why() {
    let (state, _link) = window_on_tab([Update::StyleOptions(
        "dark".to_owned(),
        Err("no such style".to_owned()),
    )]);
    assert_eq!(
        state.style_options(),
        StyleOptions::Unreadable("no such style".to_owned())
    );
}

#[test]
fn each_style_is_offered_with_its_variants_and_an_output_can_match_the_default() {
    let (state, _link) = window_reading(
        with_variants(&json!({ "style": "dark", "style_variant": "night" })),
        [],
    );
    let titles = |scope: &Scope| -> Vec<String> {
        state
            .variants_offered(scope)
            .into_iter()
            .map(|offered| offered.title)
            .collect()
    };
    let known = ["dark", "dark (dusk)", "dark (night)", "default", "light"];
    assert_eq!(titles(&everywhere()), known);
    let own = on_output("HDMI-A-1");
    let offered = titles(&own);
    assert_eq!(offered[0], "Match default: dark (night)");
    assert_eq!(offered[1..], known);
    assert_eq!(state.assigned_variant(&own), None, "it matches");
}

#[test]
fn a_variant_that_is_not_there_is_offered_as_the_choice_and_shows_the_style_as_it_comes() {
    let (state, _link) = window_reading(
        with_variants(&json!({ "style": "dark", "style_variant": "gone" })),
        [],
    );
    let offered = state.variants_offered(&everywhere());
    let last = offered.last().expect("variants are offered");
    assert_eq!(last.variant, state.assigned_variant(&everywhere()));
    assert_eq!(last.title, "dark (gone), which is not there");
    assert_eq!(state.edited_variant(), StyleVariantName::built_in("dark"));
}

#[test]
fn a_variant_is_renamed_and_deleted_once_nothing_waits_to_be_saved() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let mut told = with_variants(&look);
    told.settings.style_variants.is_unsaved = true;
    let (state, _link) = window_reading(told, []);
    assert!(!state.can_edit_style_variants());
    assert_eq!(state.unsaved_list(), "style variants");
    assert_eq!(state.save_label(), "Save style variants");

    let (mut state, link) = window_reading(with_variants(&look), []);
    assert!(state.can_edit_style_variants());
    act(&mut state, |state| {
        state.start_rename_style_variant();
    });
    assert_eq!(state.naming().map(Naming::name), Some("night"));
    act(&mut state, |state| state.type_name("evening"));
    act(&mut state, Outputs::finish_naming);
    act(&mut state, |state| {
        state.delete_style_variant(dark("night"));
    });
    assert_eq!(
        *link.sent.borrow(),
        [
            Command::EditStyleVariant(StyleVariantEdit::Rename {
                style: "dark".to_owned(),
                from: "night".to_owned(),
                to: "evening".to_owned(),
            }),
            Command::EditStyleVariant(StyleVariantEdit::Remove {
                style: "dark".to_owned(),
                name: "night".to_owned(),
            }),
        ]
    );
}

#[test]
fn why_a_variant_is_not_deleted_is_said_though_the_sinks_cannot_be_read_either() {
    let without_sinks = || Reading {
        sinks: Err("no sound server".to_owned()),
        ..with_variants(&json!({ "style": "dark", "style_variant": "night" }))
    };
    let (mut state, link) = window_reading(without_sinks(), []);
    assert_eq!(state.problem(), Some("no sound server"));
    act(&mut state, |state| {
        state.delete_style_variant(dark("night"));
    });
    link.tell(Update::Refused("it is in use".to_owned()));
    link.tell(Update::Reading(Box::new(without_sinks())));
    act(&mut state, |_| {});
    assert_eq!(state.problem(), Some("it is in use"));
}

#[test]
fn an_output_with_a_style_of_its_own_is_marked_in_the_picture() {
    let (mut state, link) = window_on_tab([]);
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
        state.assign_variant(&everywhere(), Some(&StyleVariantName::built_in("light")));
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
    assert!(!state.has_newer_options(), "the same");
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
    assert!(state.has_newer_options());
    let count = |state: &State| match state.style_options() {
        StyleOptions::Read(read) => read.len(),
        StyleOptions::Reading | StyleOptions::Unreadable(_) => 0,
    };
    assert_eq!(count(&state), 1, "not yet");
    act(&mut state, Outputs::show_newer_options);
    assert!(!state.has_newer_options());
    assert_eq!(count(&state), 2);
}
