//! Closing the window: at once with nothing changed, else after asking
//! whether to save the changes or drop them.

use egui::{ViewportCommand, ViewportEvent, ViewportId};

use super::*;

/// Returns a window whose default interface settings are changed and not
/// saved, or not changed.
fn window_changed(is_changed: bool) -> (OutputsApp<FakeLink>, FakeLink) {
    let mut read = reading(&json!({}));
    read.settings.is_interface_unsaved = is_changed;
    window_of(read)
}

/// Tells the window it is asked to close, and returns whether it kept
/// itself open.
fn ask_to_close(harness: &mut Harness<'_>) -> bool {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    sends(harness, &ViewportCommand::CancelClose)
}

/// Returns whether the window sent `command` to its viewport in the last
/// frame.
fn sends(harness: &Harness<'_>, command: &ViewportCommand) -> bool {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(command))
}

/// Tells the window vaht's settings are as saved, and returns whether it
/// closed then.
fn settled_closes(harness: &mut Harness<'_>, link: &FakeLink) -> bool {
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(reading(&json!({})))));
    // The frame that takes the reading closes.
    harness.step();
    sends(harness, &ViewportCommand::Close)
}

#[test]
fn with_nothing_changed_the_window_closes_at_once() {
    let (mut app, _link) = window_changed(false);
    let mut harness = harness_of(&mut app);
    assert!(!ask_to_close(&mut harness));
    assert!(
        harness
            .query_by_label("Save changes before closing?")
            .is_none()
    );
}

#[test]
fn with_changes_not_saved_closing_asks_and_cancel_stays() {
    let (mut app, _link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    assert!(ask_to_close(&mut harness), "kept open");
    harness.run();
    harness.get_by_label("Save changes before closing?");
    harness.get_by_label("Not saved: interface.");
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(
        harness
            .query_by_label("Save changes before closing?")
            .is_none()
    );
}

#[test]
fn save_and_close_saves_then_closes() {
    let (mut app, link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    ask_to_close(&mut harness);
    harness.run();
    harness.get_by_label("Save defaults, then close").click();
    // Steps: the spinner shown while waiting keeps repainting.
    harness.run_steps(2);
    assert!(link.sent.borrow().contains(&Command::SaveSettings));
    assert!(!sends(&harness, &ViewportCommand::Close), "not saved yet");
    harness.get_by_label("Saving…");
    assert!(settled_closes(&mut harness, &link));
}

#[test]
fn close_without_saving_closes_leaving_the_changes_in_effect() {
    let (mut app, link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    ask_to_close(&mut harness);
    harness.run();
    harness.get_by_label_contains("They are in effect now");
    assert!(
        harness
            .query_by_label_contains("held only by this window")
            .is_none(),
        "vaht holds them"
    );
    harness.get_by_label("Close without saving").click();
    harness.step();
    assert!(sends(&harness, &ViewportCommand::Close));
    // Its own close comes back to it as one asked for.
    assert!(!ask_to_close(&mut harness), "it asks again instead");
    assert!(link.sent.borrow().is_empty(), "nothing saved or dropped");
}

#[test]
fn closing_says_a_layout_not_applied_is_dropped() {
    let (mut app, _link) = window_changed(false);
    let mut harness = harness_of(&mut app);
    // Turned off and not applied.
    harness.get_by_label("On").click();
    harness.run();
    assert!(ask_to_close(&mut harness), "kept open");
    harness.run();
    harness.get_by_label_contains("held only by this window");
}

#[test]
fn a_save_vaht_refuses_asks_again_saying_why() {
    let (mut app, link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    ask_to_close(&mut harness);
    harness.run();
    harness.get_by_label("Save defaults, then close").click();
    harness.run_steps(2);
    link.to_tell.borrow_mut().push_back(Update::Refused(
        "settings.toml cannot be written".to_owned(),
    ));
    harness.run();
    assert!(!sends(&harness, &ViewportCommand::Close));
    assert_eq!(
        harness
            .get_all_by_label("settings.toml cannot be written")
            .count(),
        2,
        "in the prompt, and along the bottom"
    );
    harness.get_by_label("Save defaults, then close");
}

#[test]
fn a_sound_server_out_of_reach_does_not_keep_the_window_from_closing() {
    let (mut app, link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    ask_to_close(&mut harness);
    harness.run();
    harness.get_by_label("Save defaults, then close").click();
    harness.run_steps(2);
    let mut saved = reading(&json!({}));
    saved.sinks = Err("pactl cannot connect".to_owned());
    link.to_tell
        .borrow_mut()
        .push_back(Update::Reading(Box::new(saved)));
    harness.step();
    assert!(sends(&harness, &ViewportCommand::Close));
}

#[test]
fn a_window_opened_again_can_revert_what_was_left_unsaved() {
    // vaht, not the window, knows its settings are changed and not saved.
    let (mut app, link) = window_changed(true);
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Not saved: interface");
    harness.get_by_label("Revert").click();
    harness.run();
    assert_eq!(link.sent.borrow().last(), Some(&Command::RevertSettings));
}
