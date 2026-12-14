//! The button that installs or removes vaht's mako appearance.

use eframe::egui::{self, Ui};

use crate::mako::MakoAppearance;

/// The panel's state.
#[derive(Debug, Default)]
pub(crate) struct MakoPanel {
    /// Where the appearance goes; none without mako, which hides the panel.
    appearance: Option<MakoAppearance>,
    /// Why the last press did nothing.
    failure: Option<String>,
}

impl MakoPanel {
    /// What the search box is matched against.
    const SEARCHED: &str = "notifications mako appearance";

    /// The panel for `appearance`.
    pub(crate) fn new(appearance: Option<MakoAppearance>) -> Self {
        Self {
            appearance,
            failure: None,
        }
    }

    /// Draws the panel, unless there is no mako or `search` asks for
    /// something else; `reload` is called after a change.
    pub(crate) fn show(&mut self, ui: &mut Ui, search: &str, reload: impl FnOnce()) {
        let Some(appearance) = &self.appearance else {
            return;
        };
        if !Self::SEARCHED.contains(&search.trim().to_lowercase()) {
            return;
        }
        ui.heading("Notification appearance");
        let is_installed = appearance.is_installed();
        let label = if is_installed {
            "Remove vaht's mako appearance"
        } else {
            "Install vaht's mako appearance"
        };
        let pressed = ui
            .button(label)
            .on_hover_text(
                "Soft dark and rounded. It is one file of its own, vaht.conf, and \
                 one line at the top of mako's config that includes it; your \
                 settings below it win.",
            )
            .clicked();
        if pressed {
            let changed = if is_installed {
                appearance.remove()
            } else {
                appearance.install()
            };
            self.failure = changed.err().map(|error| format!("{error:#}"));
            reload();
        }
        if let Some(failure) = &self.failure {
            ui.colored_label(egui::Color32::LIGHT_RED, failure);
        }
        ui.add_space(8.0);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    use super::*;

    #[test]
    fn the_button_installs_then_offers_to_remove() {
        let root = tempfile::tempdir().expect("a directory");
        let appearance = MakoAppearance::new(root.path(), root.path());
        let mut panel = MakoPanel::new(Some(appearance.clone()));
        let reloads = Cell::new(0);
        let mut harness = Harness::new_ui(|ui| {
            panel.show(ui, "", || reloads.set(reloads.get() + 1));
        });
        harness
            .get_by_label("Install vaht's mako appearance")
            .click();
        harness.run();
        assert!(appearance.is_installed());
        harness
            .get_by_label("Remove vaht's mako appearance")
            .click();
        harness.run();
        assert!(!appearance.is_installed());
        assert_eq!(reloads.get(), 2);
    }
}
