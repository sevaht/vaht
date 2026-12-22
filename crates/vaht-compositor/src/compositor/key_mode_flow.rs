//! Showing and hiding the popup of the key mode that is on
//! ([`crate::key_mode_popup`]).

use std::time::Duration;

use vaht_ipc::PopupShow;

use crate::Compositor;
use crate::config::{KeyChord, KeyLookup, KeyModeSwitch, PopupView};
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::Timer;
use crate::key_mode_popup::{KEY_MODE_POPUP_HIDDEN, KEY_MODE_POPUP_SHOWN};
use crate::typesetting::Typesetting;

/// How long a popup that shows on entry stays.
const ON_ENTRY_SHOWN_FOR: Duration = Duration::from_secs(3);
/// How long the note that shortcuts are on again stays.
const SHORTCUTS_ON_SHOWN_FOR: Duration = Duration::from_millis(1500);

impl Compositor {
    /// Makes the popup follow the key mode that is on, if another is on than it
    /// follows.
    ///
    /// Shown for a mode that has it on while it lasts, shown a moment for one
    /// that has it on entry, and gone when none is on.
    pub(crate) fn sync_key_mode_popup(&mut self) {
        let is_same =
            self.input.key_mode().map(|switch| &switch.name) == self.key_mode_popup.mode.as_ref();
        if !is_same {
            self.redraw_key_mode_popup();
        }
    }

    /// Makes the popup follow the key mode that is on, as
    /// [`Compositor::sync_key_mode_popup`] does.
    ///
    /// It does so even if it is the one it follows.
    ///
    /// What it says may have changed, as when the bindings were read again.
    pub(crate) fn redraw_key_mode_popup(&mut self) {
        let switch = self.input.key_mode().cloned();
        let name = switch.as_ref().map(|switch| switch.name.clone());
        let was_on_entry = self
            .key_mode_popup
            .mode
            .as_ref()
            .and_then(|mode| self.config.bindings.popup_view(&KeyModeSwitch::named(mode)))
            .is_some_and(|view| view.show == PopupShow::OnEntry);
        self.key_mode_popup.mode = name;
        let was_shown = self.hide_key_mode_popup_now();
        match switch {
            Some(switch) => {
                let Some(view) = self.config.bindings.popup_view(&switch) else {
                    return;
                };
                match view.show {
                    PopupShow::WhileOn => self.show_key_mode_popup(&view, None),
                    PopupShow::OnEntry => {
                        self.show_key_mode_popup(&view, Some(ON_ENTRY_SHOWN_FOR));
                    }
                    PopupShow::Never => {
                        if was_shown {
                            self.schedule_render();
                        }
                    }
                }
            }
            None if was_on_entry => {
                let view = PopupView {
                    title: "Shortcuts on".to_owned(),
                    show: PopupShow::OnEntry,
                    rows: Vec::new(),
                    end_keys: Vec::new(),
                    end_phrase: String::new(),
                    note: None,
                };
                self.show_key_mode_popup(&view, Some(SHORTCUTS_ON_SHOWN_FOR));
            }
            None => {
                if was_shown {
                    self.schedule_render();
                }
            }
        }
    }

    /// Shows the popup again, for a moment.
    ///
    /// It does so if the key mode on has it on entry and `chord` is a key only
    /// `[keys]` binds.
    ///
    /// A reminder of why it does nothing.
    pub(crate) fn remind_of_key_mode(&mut self, chord: KeyChord) {
        let Some(switch) = self.input.key_mode().cloned() else {
            return;
        };
        let bindings = &self.config.bindings;
        let is_bound = |mode| !matches!(bindings.key(mode, &[], chord), KeyLookup::Unbound);
        if is_bound(Some(&switch.name)) || !is_bound(None) {
            return;
        }
        let Some(view) = bindings.popup_view(&switch) else {
            return;
        };
        if view.show == PopupShow::OnEntry {
            let mut view = view;
            if view.rows.is_empty() {
                "Shortcuts are off".clone_into(&mut view.title);
                view.note = None;
            }
            self.show_key_mode_popup(&view, Some(ON_ENTRY_SHOWN_FOR));
        }
    }

    /// Draws `view` on the pointer's output, hiding it after `shown_for`
    /// if that is given.
    fn show_key_mode_popup(&mut self, view: &PopupView, shown_for: Option<Duration>) {
        let bounds = self.pointer_output_bounds();
        let look = self.look_at(bounds.loc.to_f64());
        let style = self.config.looks.style(look);
        self.typesetter.set_scale(self.outputs.scale_over(bounds));
        self.key_mode_popup
            .draw(view, bounds, Typesetting::new(style, &mut self.typesetter));
        tracing::debug!(mode = %view.title, "{KEY_MODE_POPUP_SHOWN}");
        self.key_mode_popup.hide_timer = None;
        if let Some(shown_for) = shown_for {
            let handles = EventLoopHandles::new(&self.loop_handle, &self.ledger);
            match Timer::once(
                handles.handle,
                handles.ledger,
                shown_for,
                Compositor::hide_key_mode_popup,
            ) {
                Ok(timer) => self.key_mode_popup.hide_timer = Some(timer),
                Err(error) => tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "the key mode popup cannot wait to hide"
                ),
            }
        }
        self.schedule_render();
    }

    /// Hides the popup without asking for a frame; returns whether it was
    /// shown.
    fn hide_key_mode_popup_now(&mut self) -> bool {
        self.key_mode_popup.hide_timer = None;
        let was_shown = self.key_mode_popup.shown.take().is_some();
        if was_shown {
            tracing::debug!("{KEY_MODE_POPUP_HIDDEN}");
        }
        was_shown
    }

    /// Hides the popup: its time ran out.
    pub(crate) fn hide_key_mode_popup(&mut self) {
        if self.hide_key_mode_popup_now() {
            self.schedule_render();
        }
    }
}
