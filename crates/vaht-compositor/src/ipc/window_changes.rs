//! What changed of the windows, for clients that would rather not be sent all
//! of them each time.

use vaht_ipc::{Event, WindowDescription};

/// The windows as they were last told of.
#[derive(Debug, Default)]
pub(super) struct WindowChanges {
    /// Each window, topmost first.
    known: Vec<WindowDescription>,
}

impl WindowChanges {
    /// Returns what to tell those who knew the windows until now, `windows`
    /// being what they are now; none if nothing changed of any.
    pub(super) fn follow(&mut self, windows: Vec<WindowDescription>) -> Option<Event> {
        let before = std::mem::replace(&mut self.known, windows);
        let known = |id| before.iter().find(|window| window.id == id);
        let mut opened = Vec::new();
        let mut changed = Vec::new();
        for window in &self.known {
            match known(window.id) {
                None => opened.push(window.clone()),
                Some(before) if before != window => changed.push(window.clone()),
                Some(_) => {}
            }
        }
        let closed: Vec<u64> = before
            .iter()
            .map(|window| window.id)
            .filter(|id| !self.known.iter().any(|window| window.id == *id))
            .collect();
        let is_same = opened.is_empty() && changed.is_empty() && closed.is_empty();
        (!is_same).then_some(Event::WindowChanges {
            opened,
            changed,
            closed,
        })
    }

    /// Returns what to tell one who knows none of the windows: that each
    /// opened.
    pub(super) fn every(&self) -> Event {
        Event::WindowChanges {
            opened: self.known.clone(),
            changed: Vec::new(),
            closed: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{AreaDescription, WindowPlacement};

    use super::*;

    /// A window with this id and title.
    fn window(id: u64, title: &str) -> WindowDescription {
        let area = AreaDescription {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        WindowDescription {
            id,
            toplevel_identifier: None,
            x11_window: None,
            title: title.to_owned(),
            app_id: String::new(),
            tag: None,
            description: None,
            workspace: Some(1),
            is_focused: false,
            output: None,
            area,
            content_area: area,
            placement: WindowPlacement::Floating,
            layer: "normal".to_owned(),
            alpha: 255,
            pid: None,
            is_x11: false,
            is_minimized: false,
            is_shaded: false,
            is_unresponsive: false,
            wants_attention: false,
            parent: None,
        }
    }

    #[test]
    fn only_what_changed_is_told() {
        let mut changes = WindowChanges::default();
        assert_eq!(changes.follow(Vec::new()), None, "there never was one");
        changes.follow(vec![window(1, "a"), window(2, "b"), window(3, "c")]);
        assert_eq!(
            changes.follow(vec![window(4, "d"), window(2, "new"), window(1, "a")]),
            Some(Event::WindowChanges {
                opened: vec![window(4, "d")],
                changed: vec![window(2, "new")],
                closed: vec![3],
            })
        );
        assert_eq!(
            changes.follow(vec![window(1, "a"), window(2, "new"), window(4, "d")]),
            None,
            "stacked otherwise, each is as it was"
        );
    }
}
