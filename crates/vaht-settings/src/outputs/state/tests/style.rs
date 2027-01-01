//! The Style tab: the style variant each output shows, the one edited, and
//! where a change goes.

use vaht_ipc::{
    DialogTheme, StyleOptionChoice, StyleOptionKind, StyleVariantEdit, StyleVariants, UsesOfRemoved,
};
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
        .map(|theme| theme.title().to_owned())
        .collect()
}

/// Returns the variant `scope` is assigned itself.
fn assigned(state: &State, scope: &Scope) -> Option<StyleVariantName> {
    match state.variant_choice(scope) {
        VariantChoice::Variant(variant) => Some(variant),
        VariantChoice::Wider => None,
        VariantChoice::New => panic!("no scope shows one not made yet"),
    }
}

/// Returns the variant edited.
fn edited(state: &State) -> StyleVariantName {
    state.edited_variant()
}

/// Returns the variant `name` of the style `dark`.
fn dark(name: &str) -> StyleVariantName {
    StyleVariantName::named("dark", name)
}

/// Returns what vaht says with the look of the settings `look`, and `dark`
/// having the variants `night`, and `dusk` whose parent that is.
fn with_variants(look: &Value) -> Reading {
    let mut told = reading(&json!({}));
    let look: Look =
        serde_json::from_value(look.clone()).expect("the test's JSON has the type's shape");
    told.settings.current_look = look.clone();
    told.settings.general_look = look;
    told.settings.style_variants.all = serde_json::from_value(json!({
        "dark": {
            "night": { "style_options": { "size": "large" } },
            "dusk": { "parent": "night" },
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
fn a_variant_is_assigned_to_the_default_and_to_an_output_until_it_is_the_same_again() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, link) = window_reading(with_variants(&look), []);
    let own = on_output("HDMI-A-1");
    assert_eq!(assigned(&state, &own), None);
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
    assert_eq!(assigned(&state, &own), Some(dark("night")));
    assert_eq!(
        edits_sent(&link),
        [
            set("outputs.HDMI-A-1.style", json!("dark")),
            set("outputs.HDMI-A-1.style_variant", json!("night")),
        ]
    );
    link.sent.borrow_mut().clear();
    act(&mut state, |state| {
        state.assign_variant::<StyleVariantName>(&own, None);
    });
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: key("outputs.HDMI-A-1")
        }]
    );
    assert_eq!(assigned(&state, &own), None);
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
        state.change_variant::<StyleVariantName>(StyleVariantChange::DialogTheme(Some(
            DialogTheme::Named("Orchis".into()),
        )));
    });
    let written = "style_variants.dark.night.dialog_theme";
    assert_eq!(edits_sent(&link), [set(written, json!("Orchis"))]);
    let shown = |state: &State| {
        let shown = state.dialog_theme_shown();
        (shown.theme.title().to_owned(), shown.is_own)
    };
    assert_eq!(shown(&state), ("Orchis".to_owned(), true));
    act(&mut state, |state| state.edit_variant(dark("dusk")));
    assert_eq!(shown(&state), ("Orchis".to_owned(), false), "its parent's");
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
fn an_option_is_the_parents_until_another_is_chosen_and_after_a_reset() {
    let look = json!({ "style": "dark", "style_variant": "dusk" });
    let (mut state, link) = window_reading(with_variants(&look), [dark_options()]);
    let StyleOptions::Read(read) = state.style_options() else {
        panic!("the options are read");
    };
    assert_eq!(read[0].option.chosen, "large", "that of night");
    assert!(!read[0].is_own);
    assert!(!state.can_reset_style_variant());
    choose(&mut state, "size", None);
    assert_eq!(edits_sent(&link), [], "it is so already");
    // The style's default is not the parent's choice.
    choose(&mut state, "size", Some("small"));
    let size = "style_variants.dark.dusk.style_options.size";
    assert_eq!(edits_sent(&link), [set(size, json!("small"))]);
    assert!(state.can_reset_style_variant());
    // A reset and the parent's own choice come to the same.
    for choice in [None, Some("large")] {
        choose(&mut state, "size", Some("small"));
        link.sent.borrow_mut().clear();
        choose(&mut state, "size", choice);
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Unset { path: key(size) }],
            "{choice:?}"
        );
    }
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
    // The output shows Default's, so the new one is every output's.
    assert_eq!(assigned(&state, &everywhere()), Some(tinted.clone()));
    assert_eq!(assigned(&state, &on_output("HDMI-A-1")), None);
    assert_eq!(edited(&state), tinted);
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
    assert_eq!(assigned(&state, &everywhere()), Some(tinted));
    assert_eq!(
        state.uses_of_edited::<StyleVariantName>().sentence(),
        "Not used anywhere."
    );
}

#[test]
fn a_new_variants_parent_is_what_its_output_showed_and_it_is_shown_there() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, _link) = window_reading(with_variants(&look), []);
    let own = on_output("HDMI-A-1");
    act(&mut state, |state| {
        state.choose_variant::<StyleVariantName>(&own, &VariantChoice::New);
    });
    give_name(&mut state, " crimson ");
    assert_eq!(assigned(&state, &own), Some(dark("crimson")));
    assert_eq!(edited(&state), dark("crimson"));
    assert_eq!(state.parent_of_edited(), Some(dark("night")));
    let parents: Vec<String> = state
        .parents_offered::<StyleVariantName>()
        .into_iter()
        .map(|offered| offered.title)
        .collect();
    assert_eq!(parents, ["dark", "dusk", "night"]);
    act(&mut state, |state| state.edit_variant(dark("night")));
    let parents: Vec<StyleVariantName> = state
        .parents_offered()
        .into_iter()
        .map(|offered| offered.value)
        .collect();
    assert_eq!(
        parents,
        [StyleVariantName::built_in("dark")],
        "it is the parent of the others"
    );
}

#[test]
fn the_variant_edited_is_the_selected_outputs_until_another_is_chosen() {
    let look = json!({
        "style": "dark",
        "outputs": { "HDMI-A-1": { "style": "dark", "style_variant": "night" } },
    });
    let (mut state, _link) = window_reading(with_variants(&look), []);
    assert_eq!(edited(&state), dark("night"));
    assert_eq!(
        state.uses_of_edited::<StyleVariantName>().sentence(),
        "Used by HDMI-A-1. Parent of dusk (dark)."
    );
    act(&mut state, |state| state.edit_variant(dark("dusk")));
    assert_eq!(edited(&state), dark("dusk"));
    act(&mut state, |state| state.select_output("DP-2"));
    assert_eq!(edited(&state), StyleVariantName::built_in("dark"));
    act(&mut state, |state| state.select_output("HDMI-A-1"));
    assert_eq!(edited(&state), dark("night"), "not dusk again");
}

#[test]
fn editing_what_a_line_shows_selects_its_output() {
    let look = json!({
        "style": "light",
        "outputs": { "DP-2": { "style": "dark", "style_variant": "night" } },
    });
    let (mut state, link) = window_reading(with_variants(&look), []);
    act(&mut state, |state| {
        state.edit_variant_of::<StyleVariantName>(&on_output("DP-2"));
    });
    assert_eq!(state.output(), Some("DP-2"));
    assert_eq!(edited(&state), dark("night"));
    act(&mut state, |state| {
        state.edit_variant_of::<StyleVariantName>(&everywhere());
    });
    assert_eq!(state.output(), Some("DP-2"), "the Default is no output");
    assert_eq!(edited(&state), StyleVariantName::built_in("light"));
    assert_eq!(edits_sent(&link), []);
}

#[test]
fn every_output_has_a_line_and_one_not_connected_says_so() {
    let look = json!({ "outputs": { "DP-9": { "style": "light" } } });
    let (state, _link) = window_reading(with_variants(&look), []);
    let listed = state.listed_scopes(&state.model().shown_look());
    let titles: Vec<String> = listed
        .scopes()
        .iter()
        .map(|scope| state.listed_title(scope, &state.model().shown_look()))
        .collect();
    assert_eq!(
        titles,
        ["Default", "HDMI-A-1", "DP-2", "DP-9 (not connected)"]
    );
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
fn each_style_is_offered_with_its_variants_and_an_output_can_be_as_the_default() {
    let (state, _link) = window_reading(
        with_variants(&json!({ "style": "dark", "style_variant": "night" })),
        [],
    );
    let titles = |scope: &Scope| -> Vec<String> {
        state
            .variants_offered::<StyleVariantName>(scope)
            .into_iter()
            .map(|offered| offered.title)
            .collect()
    };
    let known = [
        "dark",
        "dusk (dark)",
        "night (dark)",
        "Classic",
        "light",
        "New variant…",
    ];
    assert_eq!(titles(&everywhere()), known);
    let own = on_output("HDMI-A-1");
    let offered = titles(&own);
    assert_eq!(offered[0], "Same as Default");
    assert_eq!(offered[1..], known);
    assert_eq!(assigned(&state, &own), None, "it is as the Default");
}

#[test]
fn a_variant_that_is_not_there_is_offered_as_the_choice_and_shows_the_style_as_it_comes() {
    let (state, _link) = window_reading(
        with_variants(&json!({ "style": "dark", "style_variant": "gone" })),
        [],
    );
    let offered = state.variants_offered::<StyleVariantName>(&everywhere());
    let [.., last, new] = offered.as_slice() else {
        panic!("variants are offered: {offered:?}");
    };
    assert_eq!(new.value, VariantChoice::New);
    assert_eq!(last.value, state.variant_choice(&everywhere()));
    assert_eq!(last.title, "gone (dark), which is not there");
    assert_eq!(edited(&state), StyleVariantName::built_in("dark"));
}

#[test]
fn a_variant_in_use_is_renamed_once_nothing_waits_to_be_saved() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let mut told = with_variants(&look);
    told.settings.style_variants.is_unsaved = true;
    let (state, _link) = window_reading(told, []);
    let uses = state.uses_of_edited::<StyleVariantName>();
    assert!(!state.can_rewrite_variant(&uses));
    assert_eq!(state.unsaved_list(), "style variants");
    assert_eq!(state.save_label(), "Save style variants");

    let (mut state, link) = window_reading(with_variants(&look), []);
    assert!(state.can_rewrite_variant(&uses));
    act(&mut state, |state| {
        state.start_rename_variant::<StyleVariantName>();
    });
    assert_eq!(state.naming().map(Naming::name), Some("night"));
    act(&mut state, |state| state.type_name("evening"));
    act(&mut state, Outputs::finish_naming);
    assert_eq!(
        *link.sent.borrow(),
        [Command::EditStyleVariant(StyleVariantEdit::Rename {
            style: "dark".to_owned(),
            from: "night".to_owned(),
            to: "evening".to_owned(),
        })]
    );
}

#[test]
fn a_variant_nothing_uses_is_renamed_and_deleted_though_it_is_not_saved() {
    let look = json!({ "style": "dark" });
    let mut told = with_variants(&look);
    told.settings.style_variants.is_unsaved = true;
    let (mut state, link) = window_reading(told, []);
    act(&mut state, |state| state.edit_variant(dark("dusk")));
    let uses = state.uses_of_edited::<StyleVariantName>();
    assert!(uses.is_empty());
    assert!(state.can_rewrite_variant(&uses));
    act(&mut state, |state| {
        state.start_rename_variant::<StyleVariantName>();
    });
    act(&mut state, |state| state.type_name("evening"));
    act(&mut state, Outputs::finish_naming);
    assert_eq!(edited(&state), dark("evening"));
    assert_eq!(state.parent_of_edited(), Some(dark("night")), "as it was");
    act(&mut state, |state| {
        state.delete_variant(&dark("evening"), &uses);
    });
    assert_eq!(
        edited(&state),
        StyleVariantName::built_in("dark"),
        "what is shown is edited once it is gone"
    );
    let path =
        |name: &str| StyleVariants::key_of(&dark(name), &[]).expect("it has a name of its own");
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Set {
                path: path("evening"),
                value: json!({ "parent": "night" }),
            },
            ConfigEdit::Unset { path: path("dusk") },
            ConfigEdit::Unset {
                path: path("evening"),
            },
        ]
    );
}

#[test]
fn a_variant_in_use_is_deleted_with_its_uses_given_its_parent() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, link) = window_reading(with_variants(&look), []);
    let uses = state.uses_of_edited::<StyleVariantName>();
    assert_eq!(uses.sentence(), "Used by Default. Parent of dusk (dark).");
    assert_eq!(
        uses.once_removed("dark"),
        "Default will show its parent, dark. dusk (dark) will stay the same, keeping what came \
         from it."
    );
    act(&mut state, |state| {
        state.delete_variant(&dark("night"), &uses);
    });
    assert_eq!(
        *link.sent.borrow(),
        [Command::EditStyleVariant(StyleVariantEdit::Remove {
            style: "dark".to_owned(),
            name: "night".to_owned(),
            uses: UsesOfRemoved::UseParent,
        })]
    );
}

#[test]
fn a_new_variant_of_the_one_edited_is_made_without_being_shown() {
    let look = json!({ "style": "dark", "style_variant": "night" });
    let (mut state, _link) = window_reading(with_variants(&look), []);
    act(
        &mut state,
        Outputs::start_child_of_edited::<StyleVariantName>,
    );
    give_name(&mut state, "spare");
    assert_eq!(edited(&state), dark("spare"));
    assert_eq!(state.parent_of_edited(), Some(dark("night")));
    assert_eq!(
        state.uses_of_edited::<StyleVariantName>().sentence(),
        "Not used anywhere."
    );
    assert_eq!(assigned(&state, &everywhere()), Some(dark("night")));
}

#[test]
fn absorbing_the_parent_names_what_becomes_the_variants_own() {
    let look = json!({ "style": "dark", "style_variant": "dusk" });
    let (mut state, link) = window_reading(with_variants(&look), [dark_options()]);
    let asked = state
        .absorbing_asked::<StyleVariantName>()
        .expect("its parent is not the style as it comes");
    assert_eq!(asked.headline, "Have dusk absorb its parent, night?");
    assert!(
        asked
            .consequence
            .contains("What it has from night becomes its own: Size."),
        "{}",
        asked.consequence
    );
    assert!(asked.consequence.contains("Its parent is then dark"));
    act(&mut state, Outputs::absorb_parent::<StyleVariantName>);
    assert_eq!(
        edits_sent(&link),
        [set(
            "style_variants.dark.dusk",
            json!({ "style_options": { "size": "large" } })
        )]
    );
    assert_eq!(state.unsaved_list(), "style variants", "Revert undoes it");
    act(&mut state, |state| state.edit_variant(dark("night")));
    assert_eq!(state.absorbing_asked::<StyleVariantName>(), None);
}

#[test]
fn why_a_variant_is_not_deleted_is_said_though_the_sinks_cannot_be_read_either() {
    let without_sinks = || Reading {
        sinks: Err("no sound server".to_owned()),
        ..with_variants(&json!({ "style": "dark", "style_variant": "night" }))
    };
    let (mut state, link) = window_reading(without_sinks(), []);
    assert_eq!(state.problem(), Some("no sound server"));
    let uses = state.uses_of_edited::<StyleVariantName>();
    act(&mut state, |state| {
        state.delete_variant(&dark("night"), &uses);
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
