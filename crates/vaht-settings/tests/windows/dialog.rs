//! The run, command and title dialogs.

use vaht_test_support::keys;

use crate::Desktop;

#[test]
fn what_is_typed_in_the_run_dialog_runs_when_return_is_pressed() {
    let desktop = Desktop::start();
    let mut window = desktop.open("vaht-dialog", &["run"]);
    desktop.wait_for_first_window();
    let mut keyboard = desktop.keyboard();
    keyboard.type_text("true");
    keyboard.type_chord(&[keys::ENTER]);
    desktop.vaht.wait_for_logged("program started", 1);
    assert_eq!(desktop.vaht.logged_count("what=\"true\""), 1);
    assert!(window.wait_for_exit().success());
}

#[test]
fn escape_closes_the_run_dialog_without_running_anything() {
    let desktop = Desktop::start();
    let mut window = desktop.open("vaht-dialog", &["run"]);
    desktop.wait_for_first_window();
    let mut keyboard = desktop.keyboard();
    keyboard.type_text("true");
    keyboard.type_chord(&[keys::ESCAPE]);
    assert!(window.wait_for_exit().success());
    assert_eq!(desktop.vaht.logged_count("what=\"true\""), 0);
}
