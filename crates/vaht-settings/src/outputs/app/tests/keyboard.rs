//! The window used by keyboard alone.

use super::*;

/// Presses `key` with `modifiers` and lets the window settle.
fn press(harness: &mut Harness<'_>, modifiers: egui::Modifiers, key: egui::Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
}

/// Returns the words of what has the focus, and whether all of it is within
/// the window.
fn focus(harness: &Harness<'_>) -> (String, bool) {
    let focused = harness
        .get_all(egui_kittest::kittest::By::new())
        .find(|found| found.accesskit_node().is_focused())
        .expect("something has the focus");
    let node = focused.accesskit_node();
    let words = node.label().or_else(|| node.value()).unwrap_or_default();
    (
        words,
        harness
            .ctx
            .content_rect()
            .expand(1.0)
            .contains_rect(focused.rect()),
    )
}

/// Presses Tab until what has the focus says `words`.
fn tab_to(harness: &mut Harness<'_>, words: &str) {
    for _ in 0..80 {
        press(harness, egui::Modifiers::NONE, egui::Key::Tab);
        if focus(harness).0 == words {
            return;
        }
    }
    panic!("Tab never reaches {words}");
}

/// Presses Down in an open menu until what has the focus says `words`.
fn arrow_to(harness: &mut Harness<'_>, words: &str) {
    for _ in 0..10 {
        if focus(harness).0 == words {
            return;
        }
        press(harness, egui::Modifiers::NONE, egui::Key::ArrowDown);
    }
    panic!("the arrows never reach {words}");
}

#[test]
fn what_takes_the_focus_is_scrolled_into_view() {
    let (mut app, _link) = window_of(reading(&json!({})));
    app.tab = Tab::Interface;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE[0], 420.0))
        .build_ui(|ui| app.show(ui));
    harness.run();
    for step in 0..40 {
        press(&mut harness, egui::Modifiers::NONE, egui::Key::Tab);
        let (words, is_in_sight) = focus(&harness);
        assert!(is_in_sight, "step {step}: {words:?} is out of sight");
    }
}

#[test]
fn control_with_a_page_key_or_tab_goes_round_the_tabs() {
    let (mut app, _link) = window_of(reading(&json!({})));
    let mut harness = harness_of(&mut app);
    for _ in 0..2 {
        press(&mut harness, egui::Modifiers::COMMAND, egui::Key::PageDown);
    }
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::PageUp);
    harness.get_by_label("Workspace:");
    // Ctrl+Tab goes on and, with Shift, back.
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::Tab);
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::Tab);
    let back = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    press(&mut harness, back, egui::Key::Tab);
    press(&mut harness, back, egui::Key::Tab);
    drop(harness);
    assert_eq!(app.tab, Tab::Style);
}

#[test]
fn the_profiles_menu_is_used_by_keyboard_and_a_new_name_typed_at_once() {
    let (mut app, _link) = window_of(reading(&json!({})));
    let mut harness = harness_of(&mut app);
    tab_to(&mut harness, "Profiles…");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(focus(&harness).0, "New profile…");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowDown);
    assert_ne!(focus(&harness).0, "New profile…");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowUp);
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(focus(&harness).0, "Name of the new profile");
}

#[test]
fn a_color_is_typed_into_the_field_beside_its_button() {
    let (mut app, link) = window_of(reading(&json!({})));
    app.tab = Tab::Wallpaper;
    let mut harness = harness_of(&mut app);
    harness
        .get_all_by_role_and_label(egui::accesskit::Role::TextInput, "Color")
        .next()
        .expect("the default's")
        .focus();
    harness.run();
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::A);
    harness.event(egui::Event::Text("#102030".to_owned()));
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("wallpaper.background"),
            value: json!({ "solid": "#102030" }),
        }]
    );
}

#[test]
fn a_profile_to_be_deleted_asks_with_cancel_focused_and_escape_cancels() {
    let (mut app, link) = window_of(reading(&json!({})));
    let mut harness = harness_of(&mut app);
    tab_to(&mut harness, "Profiles…");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    arrow_to(&mut harness, "Delete");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(focus(&harness).0, "Cancel");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(harness.query_by_label_contains("Really delete").is_none());
    assert_eq!(edits_sent(&link), []);
}

/// Returns which widget has the focus.
fn focused(harness: &Harness<'_>) -> egui::accesskit::NodeId {
    harness
        .get_all(egui_kittest::kittest::By::new())
        .find(|found| found.accesskit_node().is_focused())
        .expect("something has the focus")
        .accesskit_node()
        .locate()
        .0
}

#[test]
fn the_down_and_up_arrows_go_control_by_control_passing_none_over() {
    let (mut app, _link) = window_of(reading(&json!({})));
    app.tab = Tab::Style;
    let mut harness = harness_of(&mut app);
    // The last of the tabs; the tab's own controls follow.
    tab_to(&mut harness, "Profile");
    let by_tab: Vec<_> = (0..12)
        .map(|_| {
            press(&mut harness, egui::Modifiers::NONE, egui::Key::Tab);
            focused(&harness)
        })
        .collect();
    for _ in 0..12 {
        press(&mut harness, egui::Modifiers::SHIFT, egui::Key::Tab);
    }
    let down: Vec<_> = (0..12)
        .map(|_| {
            press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowDown);
            focused(&harness)
        })
        .collect();
    assert_eq!(down, by_tab);
    press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowUp);
    assert_eq!(focused(&harness), by_tab[10]);
}
