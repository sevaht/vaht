//! Closing the window: at once with nothing changed, else after asking
//! whether to save the changes or drop them.

use super::*;

/// Returns a window whose default interface settings are changed and not
/// saved, or not changed.
fn window_changed(is_changed: bool) -> (State, FakeLink) {
    let mut read = reading(&json!({}));
    read.settings.is_interface_unsaved = is_changed;
    window_of(read)
}

/// Tells the window vaht's settings are as saved, its sound server as
/// `sinks` says.
fn settle(state: &mut State, link: &FakeLink, sinks: Result<Vec<Sink>, String>) {
    let mut saved = reading(&json!({}));
    saved.sinks = sinks;
    link.tell(Update::Reading(Box::new(saved)));
    act(state, |_| {});
}

#[test]
fn with_nothing_changed_the_window_closes_at_once() {
    let (mut state, _link) = window_changed(false);
    assert!(state.ask_to_close());
    assert_eq!(*state.closing(), Closing::Not);
}

#[test]
fn with_changes_not_saved_closing_asks_and_cancel_stays() {
    let (mut state, _link) = window_changed(true);
    assert!(!state.ask_to_close(), "kept open");
    assert_eq!(*state.closing(), Closing::Asking { refused: None });
    assert_eq!(state.unsaved_list(), "interface");
    act(&mut state, |state| {
        state.answer_closing(ClosingAnswer::Stay);
    });
    assert_eq!(*state.closing(), Closing::Not);
}

#[test]
fn save_and_close_saves_then_closes() {
    let (mut state, link) = window_changed(true);
    state.ask_to_close();
    assert_eq!(state.save_label(), "Save defaults");
    act(&mut state, |state| {
        state.answer_closing(ClosingAnswer::Save);
    });
    assert!(link.sent.borrow().contains(&Command::SaveSettings));
    assert_eq!(*state.closing(), Closing::Saving, "not saved yet");
    settle(&mut state, &link, Ok(Vec::new()));
    assert_eq!(*state.closing(), Closing::Leaving);
    assert!(state.ask_to_close(), "its own close is let through");
}

#[test]
fn close_without_saving_closes_leaving_the_changes_in_effect() {
    let (mut state, link) = window_changed(true);
    state.ask_to_close();
    assert!(!state.holds_changes(), "vaht holds them");
    act(&mut state, |state| {
        state.answer_closing(ClosingAnswer::LeaveUnsaved);
    });
    assert_eq!(*state.closing(), Closing::Leaving);
    assert!(state.ask_to_close(), "its own close is let through");
    assert!(link.sent.borrow().is_empty(), "nothing saved or dropped");
}

#[test]
fn closing_says_a_layout_not_applied_is_dropped() {
    let (mut state, _link) = window_changed(false);
    act(&mut state, |state| {
        state.arrange(|arrangement| arrangement.set_enabled("HDMI-A-1", false));
    });
    assert!(!state.ask_to_close(), "kept open");
    assert!(state.holds_changes());
}

#[test]
fn a_save_vaht_refuses_asks_again_saying_why() {
    let (mut state, link) = window_changed(true);
    state.ask_to_close();
    act(&mut state, |state| {
        state.answer_closing(ClosingAnswer::Save);
    });
    link.tell(Update::Refused(
        "settings.toml cannot be written".to_owned(),
    ));
    act(&mut state, |_| {});
    assert_eq!(
        *state.closing(),
        Closing::Asking {
            refused: Some("settings.toml cannot be written".to_owned())
        }
    );
    assert_eq!(state.problem(), Some("settings.toml cannot be written"));
}

#[test]
fn a_sound_server_out_of_reach_does_not_keep_the_window_from_closing() {
    let (mut state, link) = window_changed(true);
    state.ask_to_close();
    act(&mut state, |state| {
        state.answer_closing(ClosingAnswer::Save);
    });
    settle(&mut state, &link, Err("pactl cannot connect".to_owned()));
    assert_eq!(*state.closing(), Closing::Leaving);
}

#[test]
fn a_window_opened_again_can_revert_what_was_left_unsaved() {
    // vaht, not the window, knows its settings are changed and not saved.
    let (mut state, link) = window_changed(true);
    assert_eq!(state.unsaved_list(), "interface");
    act(&mut state, Outputs::revert);
    assert_eq!(link.sent.borrow().last(), Some(&Command::RevertSettings));
}
