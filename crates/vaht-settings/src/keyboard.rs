//! What egui leaves out for someone using the keyboard alone.
//!
//! Drop-down lists and menus that take the arrows and scroll with them, a
//! window that scrolls to what has the focus, prompts that start with it, and
//! shortcuts.

use eframe::egui::{
    self, Align, ComboBox, EventFilter, FocusDirection, Id, Key, Modifiers, Response, Ui,
    WidgetText,
};

/// The entries a page key moves over.
const PAGE: usize = 8;

/// An entry of an open list or menu.
struct Entry {
    /// What drawing it returned.
    response: Response,
    /// Its words, typed to reach it; empty for one not reached so.
    words: String,
}

/// When something was first drawn since it opened, and last drawn, as egui's
/// pass numbers.
#[derive(Clone, Copy)]
struct Drawn {
    /// The first pass since it opened.
    first: u64,
    /// The latest pass.
    last: u64,
}

/// The entries of an open drop-down list or menu, as they are drawn.
#[derive(Default)]
pub(crate) struct ListItems {
    /// Each entry, in order.
    entries: Vec<Entry>,
    /// The entry chosen now.
    chosen: Option<usize>,
}

impl ListItems {
    /// Draws a drop-down list, `combo`, with the entries `content` draws, and
    /// returns its response.
    ///
    /// Opening it (Enter or Space on it) puts the focus on the chosen entry.
    /// The arrows, Home, End, the page keys and typing an entry's first letter
    /// move it, the list scrolling along; Enter or Space chooses, and Escape or
    /// Tab leaves it. The focus is then on the list again.
    pub(crate) fn drop_down(
        ui: &mut Ui,
        combo: ComboBox,
        content: impl FnOnce(&mut Ui, &mut Self),
    ) -> Response {
        let mut is_left = false;
        let shown = combo.show_ui(ui, |ui| {
            let mut items = Self::default();
            content(ui, &mut items);
            is_left = items.take_keys(ui);
        });
        if is_left {
            shown.response.request_focus();
        }
        shown.response
    }

    /// Draws a menu under a button saying `title`, with the entries `content`
    /// draws.
    ///
    /// Each is told to [`ListItems::add_button`]; it is used by keyboard as
    /// [`ListItems::drop_down`] is.
    pub(crate) fn menu(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui, &mut Self)) {
        let mut is_left = false;
        let shown = ui.menu_button(title, |ui| {
            let mut items = Self::default();
            content(ui, &mut items);
            is_left = items.take_keys(ui);
        });
        if is_left {
            shown.response.request_focus();
        }
    }

    /// Takes `response`, a button drawn in a menu, as one of its entries, and
    /// returns it.
    ///
    /// It does not take it if it cannot be used now.
    pub(crate) fn add_button(&mut self, response: Response) -> Response {
        if response.enabled() {
            self.entries.push(Entry {
                response: response.clone(),
                words: String::new(),
            });
        }
        response
    }

    /// Draws the entry `words`, marked if it is the one chosen.
    pub(crate) fn entry(
        &mut self,
        ui: &mut Ui,
        is_chosen: bool,
        words: impl Into<String>,
    ) -> Response {
        let words = words.into();
        let response = ui.selectable_label(is_chosen, WidgetText::from(words.as_str()));
        if is_chosen {
            self.chosen = Some(self.entries.len());
        }
        self.entries.push(Entry {
            response: response.clone(),
            words,
        });
        response
    }

    /// Draws the entry `words` for `value`, choosing it into `current` when
    /// picked, as egui's `selectable_value` does.
    pub(crate) fn value<Value: PartialEq>(
        &mut self,
        ui: &mut Ui,
        current: &mut Value,
        value: Value,
        words: impl Into<String>,
    ) -> Response {
        let mut response = self.entry(ui, *current == value, words);
        if response.clicked() && *current != value {
            *current = value;
            response.mark_changed();
        }
        response
    }

    /// Does what the keys pressed ask of the open list.
    ///
    /// It returns whether the list was left, by a choice or by the keyboard.
    fn take_keys(&self, ui: &mut Ui) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let is_picked = self.entries.iter().any(|entry| entry.response.clicked());
        let is_tabbed = ui.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Tab)
                || input.consume_key(Modifiers::SHIFT, Key::Tab)
        });
        if is_picked || is_tabbed {
            ui.close();
        }
        if is_picked || is_tabbed || ui.input(|input| input.key_pressed(Key::Escape)) {
            return true;
        }
        let focused = self
            .entries
            .iter()
            .position(|entry| entry.response.has_focus());
        if is_just_opened(ui, "list opened") {
            self.focus(ui, self.chosen.unwrap_or(0), Some(Align::Center));
            return false;
        }
        if let Some(at) = focused {
            // The arrows are the list's, not the window's.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    self.entries[at].response.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: false,
                    },
                );
            });
        }
        if let Some(to) = self.moved_to(ui, focused) {
            self.focus(ui, to, None);
        }
        false
    }

    /// Returns the entry the keys pressed move the focus to, `from` having it.
    fn moved_to(&self, ui: &Ui, from: Option<usize>) -> Option<usize> {
        let last = self.entries.len() - 1;
        let at = from.or(self.chosen).unwrap_or(0);
        ui.input(|input| {
            let pressed = |key| input.key_pressed(key);
            if pressed(Key::ArrowDown) {
                Some((at + 1).min(last))
            } else if pressed(Key::ArrowUp) {
                Some(at.saturating_sub(1))
            } else if pressed(Key::Home) {
                Some(0)
            } else if pressed(Key::End) {
                Some(last)
            } else if pressed(Key::PageDown) {
                Some((at + PAGE).min(last))
            } else if pressed(Key::PageUp) {
                Some(at.saturating_sub(PAGE))
            } else {
                input.events.iter().find_map(|event| {
                    if let egui::Event::Text(typed) = event {
                        self.starting_with(typed, at)
                    } else {
                        None
                    }
                })
            }
        })
    }

    /// Returns the next entry after `at`, going round, whose words start with
    /// `typed`, in either case.
    fn starting_with(&self, typed: &str, at: usize) -> Option<usize> {
        let typed = typed.to_lowercase();
        let count = self.entries.len();
        (1..=count)
            .map(|step| (at + step) % count)
            .find(|&index| self.entries[index].words.to_lowercase().starts_with(&typed))
    }

    /// Puts the focus on entry `at` and scrolls it into view.
    fn focus(&self, ui: &Ui, at: usize, align: Option<Align>) {
        let response = &self.entries[at].response;
        response.request_focus();
        response.scroll_to_me(align);
        // The next pass keeps the arrows for the list.
        ui.ctx().request_repaint();
    }
}

/// Returns whether this is the first pass or two `ui` is drawn since it
/// opened.
///
/// The first may only measure it.
///
/// `what` tells one asking apart from another.
pub(crate) fn is_just_opened(ui: &Ui, what: &str) -> bool {
    let key = ui.scope_id().with(what);
    let now = ui.ctx().cumulative_pass_nr();
    let seen: Option<Drawn> = ui.data(|data| data.get_temp(key));
    let first = match seen {
        Some(drawn) if drawn.last + 1 >= now => drawn.first,
        _ => now,
    };
    ui.data_mut(|data| data.insert_temp(key, Drawn { first, last: now }));
    now <= first + 1
}

/// Puts the focus on `response` when the prompt `ui` draws it in opens.
///
/// It is then answered from the keyboard at once.
///
/// `what` tells it apart.
pub(crate) fn start_at(ui: &Ui, response: &Response, what: &str) {
    if is_just_opened(ui, what) {
        response.request_focus();
        ui.ctx().request_repaint();
    }
}

/// Where the widget that uses Up and Down itself, having the focus, is noted.
fn arrow_keeper() -> Id {
    Id::unique("widget keeping the arrows")
}

/// Leaves Up and Down to `response`, a field they step or move about in,
/// while it has the focus. Call it each time the field is drawn.
pub(crate) fn keeps_arrows(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(arrow_keeper(), response.id));
    }
}

/// Gives the keyboard's focus to what the mouse clicks or drags, so the keys go
/// on from there.
///
/// egui does so only for text fields. Call it before drawing anything.
pub(crate) fn follow_clicks(ui: &Ui) {
    let used = ui
        .ctx()
        .interaction_snapshot(|snapshot| snapshot.clicked.or(snapshot.drag_stopped));
    let can_focus = |id: &Id| {
        ui.ctx()
            .read_response(*id)
            .is_some_and(|response| response.sense.is_focusable())
    };
    if let Some(id) = used.filter(can_focus) {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
}

/// What holds the focus for a tab's controls, after a click between them.
fn pane_id() -> Id {
    Id::unique("the pane's controls")
}

/// Takes the keyboard into the controls drawn after this when the mouse clicks
/// between them.
///
/// That is where there is nothing to focus.
///
/// The next key starts at the first of them. Call it first within their scroll
/// area.
pub(crate) fn pane(ui: &mut Ui) {
    let id = pane_id();
    let is_clicked = ui.input(|input| input.pointer.primary_clicked())
        && ui.rect_contains_pointer(ui.clip_rect())
        && ui
            .ctx()
            .interaction_snapshot(|snapshot| snapshot.clicked)
            .and_then(|clicked| ui.ctx().read_response(clicked))
            .is_none_or(|response| !response.sense.is_focusable());
    // Focusable only while it has the focus, to be passed on from: Tab does
    // not stop here. egui takes the focus from what is drawn unfocusable, or
    // is clicked outside of, so it is drawn before it is given the focus.
    let is_held = is_clicked || ui.memory(|memory| memory.has_focus(id));
    let sense = if is_held {
        egui::Sense::focusable_noninteractive()
    } else {
        egui::Sense::hover()
    };
    let here = egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO);
    ui.interact(here, id, sense);
    if is_clicked {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
}

/// Keeps Up and Down from stepping the number drawn next, so they only go past
/// it.
///
/// One is noted under the id [`passes_arrows`] has as `what`. Call it just
/// before drawing the number.
pub(crate) fn hold_back_arrows(ui: &Ui, what: &str) {
    let key = ui.scope_id().with(what);
    let number: Option<Id> = ui.data(|data| data.get_temp(key));
    if number.is_some_and(|id| ui.memory(|memory| memory.has_focus(id))) {
        ui.input_mut(|input| {
            input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
            input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
        });
    }
}

/// Notes `response` as the number [`hold_back_arrows`] is called for as
/// `what`.
pub(crate) fn passes_arrows(ui: &Ui, what: &str, response: &Response) {
    let key = ui.scope_id().with(what);
    ui.data_mut(|data| data.insert_temp(key, response.id));
}

/// Makes Down and Up go to the next control and the one before, as Tab and
/// Shift+Tab do.
///
/// egui's own choice, the nearest one that way, passes over a control standing
/// a little to the side. Call it before drawing anything.
///
/// With nothing focused, an arrow goes to the first control. Open lists and
/// menus, and fields told to [`keeps_arrows`], have the arrows to themselves.
pub(crate) fn step_by_arrows(ui: &Ui) {
    let focused = ui.memory(egui::Memory::focused);
    let keeper: Option<Id> = ui.data(|data| data.get_temp(arrow_keeper()));
    if (focused.is_some() && keeper == focused) || egui::Popup::is_any_open(ui.ctx()) {
        return;
    }
    let step = ui.input(|input| {
        let pressed = |key| input.modifiers.is_none() && input.key_pressed(key);
        let is_starting = focused.is_none()
            && [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ]
            .into_iter()
            .any(pressed);
        if is_starting || pressed(Key::ArrowDown) {
            Some(FocusDirection::Next)
        } else {
            pressed(Key::ArrowUp).then_some(FocusDirection::Previous)
        }
    });
    if let Some(step) = step {
        ui.memory_mut(|memory| memory.move_focus(step));
    }
}

/// Returns whether Ctrl and `key` were pressed, taking the press.
pub(crate) fn is_shortcut(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, key))
}

/// Takes Ctrl+Tab or Ctrl+Page Down, which go to the next of `count` tabs.
///
/// Either with Shift, or Page Up, goes back.
///
/// Returns how many tabs on to go, going round.
pub(crate) fn tab_steps(ui: &Ui, count: usize) -> Option<usize> {
    let back = Modifiers::COMMAND | Modifiers::SHIFT;
    ui.input_mut(|input| {
        // Shift first: a press with it would be taken for one without.
        if input.consume_key(back, Key::Tab) || input.consume_key(Modifiers::COMMAND, Key::PageUp) {
            Some(count - 1)
        } else {
            (input.consume_key(Modifiers::COMMAND, Key::Tab)
                || input.consume_key(Modifiers::COMMAND, Key::PageDown))
            .then_some(1)
        }
    })
}

/// Asks the window to close on Ctrl+W.
pub(crate) fn close_on_shortcut(ui: &Ui) {
    if is_shortcut(ui, Key::W) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// Scrolls the scroll area `ui` is in to the widget that just took the focus.
///
/// It does so if the widget is in it and out of sight. Call it first within
/// the area.
pub(crate) fn keep_focus_in_view(ui: &Ui) {
    let focused = ui.memory(egui::Memory::focused);
    let key = ui.scope_id().with("focus seen");
    let seen: Option<Id> = ui.data(|data| data.get_temp(key));
    if focused == seen || focused == Some(pane_id()) {
        return;
    }
    let Some(focused) = focused else {
        ui.data_mut(|data| data.remove::<Id>(key));
        return;
    };
    // One drawn for the first time has no place yet: look again next pass.
    let Some(widget) = ui.ctx().read_response(focused) else {
        ui.ctx().request_repaint();
        return;
    };
    ui.data_mut(|data| data.insert_temp(key, focused));
    if widget.layer_id == ui.layer_id() && !ui.clip_rect().contains_rect(widget.rect) {
        ui.scroll_to_rect(widget.rect, None);
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable as _};

    use super::*;

    /// A window with a long list, and what is chosen of it.
    struct Window {
        chosen: usize,
    }

    /// The names of the entries: more than a list shows at once.
    fn name(index: usize) -> String {
        format!("entry {index}")
    }

    fn harness() -> Harness<'static, Window> {
        Harness::builder()
            .with_size(egui::vec2(300.0, 400.0))
            .build_ui_state(
                |ui, window: &mut Window| {
                    let combo = ComboBox::from_id_salt("list").selected_text(name(window.chosen));
                    let mut chosen = window.chosen;
                    let label = ui.label("List:");
                    ListItems::drop_down(ui, combo, |ui, items| {
                        for index in 0..40 {
                            items.value(ui, &mut chosen, index, name(index));
                        }
                    })
                    .labelled_by(label.id);
                    window.chosen = chosen;
                    let _ = ui.button("after");
                },
                Window { chosen: 3 },
            )
    }

    /// Presses `key` and lets the window settle.
    fn press(harness: &mut Harness<'_, Window>, key: Key) {
        harness.key_press(key);
        harness.run();
    }

    /// Whether the entry `index` is focused and within the window.
    fn is_focused_in_sight(harness: &Harness<'_, Window>, index: usize) -> bool {
        let words = name(index);
        let entry = harness.get_by_label(&words);
        entry.accesskit_node().is_focused()
            && harness.ctx.content_rect().contains_rect(entry.rect())
    }

    #[test]
    fn a_list_is_opened_walked_and_chosen_from_by_keyboard() {
        let mut harness = harness();
        harness.run();
        press(&mut harness, Key::Tab);
        press(&mut harness, Key::Enter);
        assert!(is_focused_in_sight(&harness, 3), "the chosen one");
        press(&mut harness, Key::ArrowDown);
        assert!(is_focused_in_sight(&harness, 4));
        press(&mut harness, Key::End);
        assert!(is_focused_in_sight(&harness, 39), "scrolled to the end");
        press(&mut harness, Key::PageUp);
        assert!(is_focused_in_sight(&harness, 31));
        press(&mut harness, Key::Enter);
        assert_eq!(harness.state().chosen, 31);
        assert!(harness.query_by_label(&name(0)).is_none(), "closed");
        // The focus is on the list again: it opens at once.
        press(&mut harness, Key::Enter);
        assert!(is_focused_in_sight(&harness, 31));
    }

    #[test]
    fn leaving_a_list_chooses_nothing_and_goes_back_to_it() {
        for leave in [Key::Escape, Key::Tab] {
            let mut harness = harness();
            harness.run();
            press(&mut harness, Key::Tab);
            press(&mut harness, Key::Space);
            press(&mut harness, Key::ArrowUp);
            press(&mut harness, leave);
            assert_eq!(harness.state().chosen, 3, "{leave:?}");
            assert!(harness.query_by_label(&name(0)).is_none(), "{leave:?}");
            press(&mut harness, Key::Enter);
            assert!(is_focused_in_sight(&harness, 3), "{leave:?}");
        }
    }
}
