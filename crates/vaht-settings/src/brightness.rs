//! The slider that sets how bright the laptop's screen is.
//!
//! It changes the hardware at once and is no setting: nothing is saved or
//! reverted. It follows what vaht says, so keys and the menu move it too.

use eframe::egui::{self, Ui};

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
    /// something else; returns the percent the user moved it to.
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
                ui.add(egui::Slider::new(&mut percent, 1..=100).suffix("%"))
                    .labelled_by(label.id)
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
