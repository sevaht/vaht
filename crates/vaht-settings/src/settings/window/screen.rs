//! What is no setting but sits with them: the screen's brightness, which
//! changes the hardware at once, and the buttons that install vaht's
//! appearance for a notification daemon.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;

use super::{SettingsWindow, changed};
use crate::settings::notifications::{Notifications, button_words};
use crate::widgets::{self, column, row};

/// The least the screen is made bright, in percent: vaht does not turn it
/// off this way.
const LEAST_PERCENT: f64 = 1.0;

/// The most, in percent.
const MOST_PERCENT: f64 = 100.0;

/// How far an arrow key moves the brightness, in percent.
const STEP_PERCENT: f64 = 1.0;

/// How wide the slider is, in pixels.
const SLIDER_PIXELS: i32 = 300;

/// The slider that sets how bright the laptop's screen is, with its number.
///
/// It follows what vaht says, so keys and the menu move it too; while it is
/// held, what vaht says lags behind it and is not shown.
#[derive(Debug)]
pub(super) struct BrightnessRow {
    /// What holds it, hidden without a backlight.
    root: gtk::Box,
    /// The slider.
    slider: gtk::Scale,
    /// The number.
    number: gtk::SpinButton,
    /// Whether the slider is held down.
    is_held: Rc<Cell<bool>>,
}

impl BrightnessRow {
    /// Returns the row, which tells `window` where it is moved to.
    pub(super) fn new(window: &Weak<SettingsWindow>) -> Self {
        let root = column();
        root.set_visible(false);
        root.append(&widgets::strong("Screen"));
        let line = row();
        let name = widgets::label("Brightness");
        let slider = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            LEAST_PERCENT,
            MOST_PERCENT,
            STEP_PERCENT,
        );
        slider.set_draw_value(false);
        slider.set_width_request(SLIDER_PIXELS);
        widgets::labeled_by(&slider, &name);
        let number = gtk::SpinButton::with_range(LEAST_PERCENT, MOST_PERCENT, STEP_PERCENT);
        widgets::labeled_by(&number, &name);
        let is_held = Rc::new(Cell::new(false));
        let holding = gtk::GestureClick::new();
        holding.set_propagation_phase(gtk::PropagationPhase::Capture);
        let held = Rc::clone(&is_held);
        holding.connect_pressed(move |_, _, _, _| held.set(true));
        let held = Rc::clone(&is_held);
        holding.connect_stopped(move |_| held.set(false));
        let held = Rc::clone(&is_held);
        holding.connect_released(move |_, _, _, _| held.set(false));
        slider.add_controller(holding);
        let weak = Weak::clone(window);
        slider.connect_value_changed(move |slider| {
            let percent = percent_of(slider.value());
            changed(&weak, |state| state.set_brightness(percent));
        });
        let weak = Weak::clone(window);
        number.connect_value_changed(move |number| {
            let percent = percent_of(number.value());
            changed(&weak, |state| state.set_brightness(percent));
        });
        line.append(&name);
        line.append(&slider);
        line.append(&number);
        line.append(&widgets::dim("%"));
        root.append(&line);
        Self {
            root,
            slider,
            number,
            is_held,
        }
    }

    /// Returns the row, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `percent`, or hides the row for none.
    pub(super) fn show(&self, percent: Option<u8>) {
        self.root.set_visible(percent.is_some());
        let Some(percent) = percent else {
            return;
        };
        let value = f64::from(percent);
        if !self.is_held.get() && percent_of(self.slider.value()) != percent {
            self.slider.set_value(value);
        }
        if percent_of(self.number.value()) != percent {
            self.number.set_value(value);
        }
    }
}

/// Returns the percent a slider or number at `value` stands for.
fn percent_of(value: f64) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the slider's range, within a byte"
    )]
    let percent = value.clamp(LEAST_PERCENT, MOST_PERCENT).round() as u8;
    percent
}

/// The buttons that install or remove vaht's notification appearance, with
/// why the last press did nothing.
#[derive(Debug)]
pub(super) struct NotificationsRow {
    /// What holds them, hidden without a daemon.
    root: gtk::Box,
    /// A button for each daemon.
    buttons: Vec<gtk::Button>,
    /// Why the last press did nothing.
    failure: gtk::Label,
}

impl NotificationsRow {
    /// Returns a button for each of `daemons`, which have `window` press it.
    pub(super) fn new(window: &Weak<SettingsWindow>, daemons: usize) -> Self {
        let root = column();
        root.set_visible(false);
        root.append(&widgets::strong("Notification appearance"));
        let line = row();
        let buttons = (0..daemons)
            .map(|at| {
                let button = gtk::Button::new();
                let weak = Weak::clone(window);
                button.connect_clicked(move |_| {
                    changed(&weak, |state| {
                        if let Some(daemon) = state.notifications_mut().toggle(at) {
                            daemon.reload();
                        }
                    });
                });
                line.append(&button);
                button
            })
            .collect();
        root.append(&line);
        let failure = widgets::problem("");
        failure.set_visible(false);
        root.append(&failure);
        Self {
            root,
            buttons,
            failure,
        }
    }

    /// Returns the buttons, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `notifications` says, unless `search` asks for something
    /// else.
    pub(super) fn show(&self, notifications: &Notifications, search: &str) {
        self.root.set_visible(notifications.is_shown(search));
        for (button, daemon) in self.buttons.iter().zip(notifications.daemons()) {
            let words = button_words(daemon);
            if button.label().as_deref() != Some(words.as_str()) {
                button.set_label(&words);
            }
            button.set_tooltip_text(Some(daemon.explanation()));
        }
        widgets::show_words(&self.failure, notifications.failure());
    }
}
