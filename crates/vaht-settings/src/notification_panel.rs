//! The buttons that install or remove vaht's notification appearance.

use eframe::egui::Ui;

use crate::notification_appearance::NotificationDaemon;

/// The panel's state.
#[derive(Debug, Default)]
pub(crate) struct NotificationPanel {
    /// A button for each; none without a daemon, which hides the panel.
    daemons: Vec<NotificationDaemon>,
    /// Why the last press did nothing.
    failure: Option<String>,
}

impl NotificationPanel {
    /// What the search box is matched against.
    const SEARCHED: &str = "notifications dunst mako appearance";

    /// The panel for `daemons`.
    pub(crate) fn new(daemons: Vec<NotificationDaemon>) -> Self {
        Self {
            daemons,
            failure: None,
        }
    }

    /// Draws the panel, unless there is no daemon or `search` asks for
    /// something else; `reload` is called after a change.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        search: &str,
        mut reload: impl FnMut(&NotificationDaemon),
    ) {
        if self.daemons.is_empty() || !Self::SEARCHED.contains(&search.trim().to_lowercase()) {
            return;
        }
        ui.heading("Notification appearance");
        for daemon in &self.daemons {
            let verb = if daemon.is_installed() {
                "Remove"
            } else {
                "Install"
            };
            let label = format!("{verb} vaht's {} appearance", daemon.name());
            if ui
                .button(label)
                .on_hover_text(daemon.explanation())
                .clicked()
            {
                self.failure = daemon.toggle().err().map(|error| format!("{error:#}"));
                reload(daemon);
            }
        }
        if let Some(failure) = &self.failure {
            ui.colored_label(ui.visuals().error_fg_color, failure);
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
    use crate::dunst::DunstAppearance;
    use crate::mako::MakoAppearance;

    #[test]
    fn each_daemons_button_installs_then_offers_to_remove() {
        let root = tempfile::tempdir().expect("a directory");
        let daemons = vec![
            NotificationDaemon::Dunst(DunstAppearance::new(root.path(), [])),
            NotificationDaemon::Mako(MakoAppearance::new(root.path(), root.path())),
        ];
        let mut panel = NotificationPanel::new(daemons.clone());
        let reloads = Cell::new(0);
        let mut harness = Harness::new_ui(|ui| {
            panel.show(ui, "", |_| reloads.set(reloads.get() + 1));
        });
        for daemon in &daemons {
            let name = daemon.name();
            harness
                .get_by_label(&format!("Install vaht's {name} appearance"))
                .click();
            harness.run();
            assert!(daemon.is_installed(), "{name}");
            harness
                .get_by_label(&format!("Remove vaht's {name} appearance"))
                .click();
            harness.run();
            assert!(!daemon.is_installed(), "{name}");
        }
        assert_eq!(reloads.get(), 4);
    }
}
