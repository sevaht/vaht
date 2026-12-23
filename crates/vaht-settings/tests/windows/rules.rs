//! The Window rules window.

use vaht_ipc::{Reply, Request};
use vaht_test_support::keys;

use crate::{Changes, Desktop, NOT_SAVED};

/// Two rules, kitty's and then steam's.
const RULES: &str = r#"
[[rule]]
match = { app_id = "kitty" }
sticky = true

[[rule]]
match = { app_id = "steam" }
workspace = 2
"#;

/// What the window logs once it shows the rules vaht says.
const SHOWN: &str = "the rules vaht says are shown";

/// Returns the applications the rules of `desktop`'s vaht match, in order.
fn applications(desktop: &Desktop) -> Vec<String> {
    let reply = desktop
        .ipc()
        .request(&Request::RulesRead {})
        .expect("vaht says its rules");
    let Reply::Rules { rules, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    rules
        .iter()
        .map(|rule| {
            rule["match"]["app_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_rule_opened_by_the_keyboard_moves_up_with_alt_and_saves_with_control_s() {
    let desktop = Desktop::start_with_config(&[("rules.toml", RULES)]);
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-rules", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    // The first rule has the focus: the second is opened.
    keyboard.type_chord(&[keys::DOWN]);
    keyboard.type_chord(&[keys::ENTER]);
    keyboard.type_chord(&[keys::LEFT_ALT, keys::UP]);
    changes.wait_until("the rule moved up", || {
        applications(&desktop) == ["steam", "kitty"]
    });
    window.wait_for_said(NOT_SAVED);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    let file = desktop.vaht.config_directory().join("rules.toml");
    changes.wait_until("rules.toml was saved", || {
        let written = std::fs::read_to_string(&file).expect("rules.toml can be read");
        let (Some(steam), Some(kitty)) = (written.find("steam"), written.find("kitty")) else {
            panic!("rules.toml lost a rule: {written}");
        };
        steam < kitty
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn escape_leaves_the_rule_opened_unchanged() {
    let desktop = Desktop::start_with_config(&[("rules.toml", RULES)]);
    let mut window = desktop.open("vaht-rules", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::ENTER]);
    // The application's field has the focus, all of it chosen.
    keyboard.type_text("foot");
    keyboard.type_chord(&[keys::ESCAPE]);
    // With the editor closed, Alt and an arrow move nothing.
    keyboard.type_chord(&[keys::LEFT_ALT, keys::DOWN]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
    assert_eq!(applications(&desktop), ["kitty", "steam"]);
}
