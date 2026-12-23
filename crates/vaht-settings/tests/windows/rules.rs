//! The Window rules window.

use std::time::Duration;

use vaht_ipc::{Client, EventKind, Reply, Request};
use vaht_test_support::keys;

use crate::Desktop;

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

/// How long vaht has to take an edit.
const EDITING: Duration = Duration::from_secs(10);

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

/// vaht's configuration as it changes, to wait on.
struct Changes(Client);

impl Changes {
    /// Starts following the configuration of `desktop`'s vaht.
    fn follow(desktop: &Desktop) -> Self {
        let mut client = desktop.ipc();
        client
            .subscribe(vec![EventKind::Config])
            .expect("vaht takes the subscription");
        client
            .set_read_timeout(Some(EDITING))
            .expect("the line to vaht takes a deadline");
        Self(client)
    }

    /// Waits, change by change, until `is_done`, which `what` names.
    ///
    /// # Panics
    ///
    /// Panics if vaht says nothing for [`EDITING`] before then.
    fn wait_until(&mut self, what: &str, is_done: impl Fn() -> bool) {
        while !is_done() {
            if let Err(error) = self.0.next_event() {
                panic!("vaht changed nothing more before {what}: {error}");
            }
        }
    }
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
