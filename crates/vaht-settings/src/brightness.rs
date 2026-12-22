//! The slider that sets how bright the laptop's screen is.
//!
//! It changes the hardware at once and is no setting: nothing is saved or
//! reverted. It follows what vaht says, so keys and the menu move it too.

use eframe::egui::{self, Ui};

/// What the number beside the slider is noted as.
const NUMBER: &str = "brightness number";

/// The slider's state.
#[derive(Debug, Default)]
pub(crate) struct BrightnessControl {
    /// What vaht says, none without a backlight.
    percent: Option<u8>,
    /// Where the slider is held, while it is being dragged: what vaht says
    /// meanwhile lags behind it.
    held: Option<u8>,
}

impl BrightnessControl {
    /// What the search box is matched against.
    const SEARCHED: &str = "screen brightness";

    /// Takes how bright vaht says the screen is.
    pub(crate) fn follow(&mut self, percent: Option<u8>) {
        self.percent = percent;
    }

    /// Draws the slider, unless there is no backlight or `search` asks for
    /// something else.
    ///
    /// It returns the percent the user moved it to.
    pub(crate) fn show(&mut self, ui: &mut Ui, search: &str) -> Option<u8> {
        let said = self.percent?;
        if !Self::SEARCHED.contains(&search.trim().to_lowercase()) {
            return None;
        }
        let mut percent = self.held.unwrap_or(said);
        ui.heading("Screen");
        let response = ui
            .horizontal(|ui| {
                let label = ui.label("Brightness");
                // Never 0: vaht does not turn the screen off this way.
                let slider = ui
                    .add(egui::Slider::new(&mut percent, 1..=100).show_value(false))
                    .labelled_by(label.id);
                // Left and Right move the slider; Up and Down only pass the
                // number, which is at the top of the window, on the way down.
                crate::keyboard::hold_back_arrows(ui, NUMBER);
                let number = ui
                    .add(
                        egui::DragValue::new(&mut percent)
                            .range(1..=100)
                            .suffix("%"),
                    )
                    .labelled_by(label.id);
                crate::keyboard::passes_arrows(ui, NUMBER, &number);
                slider | number
            })
            .inner;
        ui.add_space(8.0);
        self.held = response.dragged().then_some(percent);
        response.changed().then(|| {
            self.percent = Some(percent);
            percent
        })
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    use super::*;

    #[test]
    fn down_passes_the_slider_and_its_number_leaving_the_brightness() {
        let mut control = BrightnessControl::default();
        control.follow(Some(50));
        let mut moved = Vec::new();
        {
            let mut harness = Harness::new_ui(|ui| {
                crate::keyboard::step_by_arrows(ui);
                moved.extend(control.show(ui, ""));
                let _ = ui.button("After");
            });
            harness.run();
            for _ in 0..3 {
                harness.key_press(egui::Key::ArrowDown);
                harness.run();
            }
            assert!(harness.get_by_label("After").is_focused());
            // Back to the slider, which Left and Right move.
            for _ in 0..2 {
                harness.key_press(egui::Key::ArrowUp);
                harness.run();
            }
            harness.key_press(egui::Key::ArrowLeft);
            harness.run();
        }
        assert_eq!(moved, [49]);
    }
}
