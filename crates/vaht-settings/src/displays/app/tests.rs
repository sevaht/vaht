use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use vaht_ipc::{
    ModeDescription, OutputDescription, OutputTransform, ProfileDescription, ProfileFields,
};

use super::*;

/// A line to a pretend vaht: what the window sends is kept, and what it is to
/// be told is handed over.
#[derive(Debug, Clone, Default)]
struct FakeLink {
    /// What the window sent.
    sent: Rc<RefCell<Vec<Command>>>,
    /// What it has yet to be told.
    to_tell: Rc<RefCell<VecDeque<Update>>>,
}

impl Link for FakeLink {
    fn send(&self, command: Command) {
        self.sent.borrow_mut().push(command);
    }

    fn receive(&self) -> Option<Update> {
        self.to_tell.borrow_mut().pop_front()
    }
}

/// The mode every monitor here has.
const MODE: ModeDescription = ModeDescription {
    width: 1920,
    height: 1080,
    refresh_millihertz: 59_951,
};

/// Returns a monitor on `connector` at `x`.
fn output(connector: &str, x: i32) -> OutputDescription {
    OutputDescription {
        connector: connector.to_owned(),
        make: "Maker".to_owned(),
        model: "Model".to_owned(),
        serial: String::new(),
        is_enabled: true,
        is_primary: x == 0,
        mode: Some(MODE),
        modes: vec![MODE],
        preferred_mode: Some(MODE),
        position: [x, 0],
        scale: 1.0,
        transform: OutputTransform::Normal,
        is_scanned_out: false,
    }
}

/// Returns a profile with its monitors connected.
fn profile(name: &str, is_applied: bool, audio: &[&str]) -> ProfileDescription {
    ProfileDescription {
        name: name.to_owned(),
        fields: ProfileFields {
            is_cycled: true,
            is_automatic: false,
            audio: audio.iter().map(|&pattern| pattern.to_owned()).collect(),
        },
        connections: vec!["DP-2".to_owned()],
        missing: Vec::new(),
        is_applied,
    }
}

/// Returns a window told of two monitors, two profiles and one sink.
fn window() -> (DisplaysApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.to_tell.borrow_mut().push_back(Update::Reading {
        outputs: vec![output("HDMI-A-1", 0), output("DP-2", 1920)],
        profiles: vec![
            profile("office", true, &["alsa_output\\.pci-", "bluez"]),
            profile("single", false, &[]),
        ],
        sinks: Ok(vec![Sink {
            name: "alsa_output.pci-0.analog-stereo".to_owned(),
            description: "Built-in Speakers".to_owned(),
        }]),
    });
    (DisplaysApp::new(link.clone()), link)
}

/// Returns a harness drawing `app` at the size of the window.
fn harness_of(app: &mut DisplaysApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

#[test]
fn the_window_shows_the_monitors_the_profiles_and_what_each_pattern_finds() {
    let (mut app, _link) = window();
    let harness = harness_of(&mut app);
    harness.get_by_label("Monitor HDMI-A-1");
    harness.get_by_label("Monitor DP-2");
    harness.get_by_label("office");
    harness.get_by_label("matches Built-in Speakers");
    harness.get_by_label("matches no device now");
    harness.get_by_label("Save to \"office\"");
}

#[test]
fn choosing_a_profile_tries_it_and_it_can_be_kept() {
    let (mut app, link) = window();
    let link_of_harness = link.clone();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("single").click();
    harness.run();
    assert_eq!(
        link.sent.borrow().as_slice(),
        [Command::Apply("single".to_owned())]
    );
    link_of_harness
        .to_tell
        .borrow_mut()
        .push_back(Update::Tried);
    // The countdown keeps asking to be drawn again, so a step at a time.
    harness.step();
    harness.step();
    harness.get_by_label("Keep").click();
    harness.step();
    harness.step();
    assert_eq!(link.sent.borrow().last(), Some(&Command::Keep));
}

#[test]
fn turning_a_monitor_off_is_applied_as_an_arrangement() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("On").click();
    harness.run();
    harness.get_by_label("Apply").click();
    harness.run();
    let sent = link.sent.borrow();
    let [Command::Arrange(outputs)] = sent.as_slice() else {
        panic!("an arrangement: {sent:?}");
    };
    assert_eq!(
        outputs
            .iter()
            .map(|output| (
                output.connector.as_str(),
                output.is_enabled,
                output.is_primary
            ))
            .collect::<Vec<_>>(),
        [("HDMI-A-1", false, false), ("DP-2", true, true)]
    );
}

#[test]
fn resolutions_rates_and_scales_are_named_apart() {
    type App = DisplaysApp<FakeLink>;
    assert_eq!(App::resolution_name([1920, 1080]), "1920×1080");
    assert_eq!(App::rate_name(59_951), "59.95 Hz");
    assert_eq!(App::rate_name(60_000), "60 Hz");
    assert_eq!(App::scale_name(1.25), "125%");
}

#[test]
fn a_pattern_finding_several_devices_says_which_and_that_the_first_is_used() {
    let (mut app, link) = window();
    let sink = |name: &str| Sink {
        name: format!("alsa_output.pci-{name}"),
        description: name.to_owned(),
    };
    if let Some(Update::Reading { sinks, .. }) = link.to_tell.borrow_mut().front_mut() {
        *sinks = Ok(vec![sink("Speakers"), sink("Television")]);
    }
    let harness = harness_of(&mut app);
    harness.get_by_label("matches 2 devices, and the first is used: Speakers, Television");
}

#[test]
fn an_arrow_steps_the_position_along_the_shared_side() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Monitor DP-2").click();
    harness.run();
    harness.get_by_label("Increase Y").click();
    harness.run();
    harness.get_by_label("Apply").click();
    harness.run();
    let sent = link.sent.borrow();
    let [Command::Arrange(outputs)] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(outputs[1].position, [1920, 1]);
}

#[test]
fn a_dragged_monitor_moves_and_its_position_follows_before_it_is_let_go() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    let start = harness.get_by_label("Monitor DP-2").rect().center();
    harness.drag_at(start);
    harness.run();
    // Far down: past the primary one's side to below it.
    harness.hover_at(start + egui::vec2(-300.0, 200.0));
    harness.run();
    let dragged = harness.get_by_label("Monitor DP-2").rect().center();
    let other = harness.get_by_label("Monitor HDMI-A-1").rect().center();
    assert!(dragged.y > other.y, "{dragged:?} is not below {other:?}");
    harness.get_by_label(
        "From the primary monitor. It slides along the side it shares; drag it to another side.",
    );
    assert!(
        harness
            .get_by_label("Increase Y")
            .accesskit_node()
            .is_disabled()
    );
    harness.drop_at(start + egui::vec2(-300.0, 200.0));
    harness.run();
}
