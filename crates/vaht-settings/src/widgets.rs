//! Small GTK pieces vaht's windows build their fields from, so each looks
//! and reads the same.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;

use crate::appearance::SPACING_PIXELS;

/// How tall a line of a field of several lines is, in pixels, at GTK's own
/// text size.
const WRITTEN_LINE_PIXELS: i32 = 20;

/// A field of several lines of monospace text, as a file writes it.
#[derive(Debug)]
pub(crate) struct WrittenField {
    /// Where the text is typed.
    pub(crate) view: gtk::TextView,
    /// What frames it and scrolls it, to place in a window.
    pub(crate) frame: gtk::ScrolledWindow,
}

/// Returns a field of `lines` lines saying `text`, which calls `typed` with
/// all it says after each change.
pub(crate) fn written(text: &str, lines: i32, typed: impl Fn(String) + 'static) -> WrittenField {
    let view = gtk::TextView::builder().monospace(true).build();
    view.buffer().set_text(text);
    view.buffer().connect_changed(move |buffer| {
        typed(
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string(),
        );
    });
    let frame = gtk::ScrolledWindow::builder()
        .child(&view)
        .min_content_height(lines * WRITTEN_LINE_PIXELS)
        .hexpand(true)
        .has_frame(true)
        .build();
    WrittenField { view, frame }
}

/// Returns a drop-down of `prompt` and then `choices`; it says the prompt
/// until one is chosen.
pub(crate) fn prompted(prompt: &str, choices: &[&str]) -> gtk::DropDown {
    let mut words = vec![prompt];
    words.extend_from_slice(choices);
    gtk::DropDown::from_strings(&words)
}

/// Returns where in its choices what a drop-down of [`prompted`] chose is,
/// from its `selected`; none while it says its prompt.
pub(crate) fn prompted_choice(selected: u32) -> Option<usize> {
    index(selected)?.checked_sub(1)
}

/// Returns whether the focus is in `part`, or is `part`.
pub(crate) fn has_focus_within(part: &impl IsA<gtk::Widget>) -> bool {
    part.root()
        .and_then(|root| RootExt::focus(&root))
        .is_some_and(|focus| focus == *part.upcast_ref() || focus.is_ancestor(part))
}

/// Returns a label of `words`, at the start of its place.
pub(crate) fn label(words: &str) -> gtk::Label {
    gtk::Label::builder().label(words).xalign(0.0).build()
}

/// Returns a dim label of `words`, for what explains.
pub(crate) fn dim(words: &str) -> gtk::Label {
    let label = label(words);
    label.set_wrap(true);
    label.add_css_class("dim-label");
    label
}

/// Returns a heading of a part of a window.
pub(crate) fn strong(words: &str) -> gtk::Label {
    let label = label(words);
    label.add_css_class("heading");
    label
}

/// Returns a label of `words` saying what went wrong.
pub(crate) fn problem(words: &str) -> gtk::Label {
    let label = label(words);
    label.set_wrap(true);
    label.add_css_class("error");
    label
}

/// Returns a one-line field of `text`, `characters` wide.
pub(crate) fn entry(text: &str, characters: i32) -> gtk::Entry {
    gtk::Entry::builder()
        .text(text)
        .width_chars(characters)
        .build()
}

/// Sets the text of `entry` to `text`, unless it says that already, which
/// would move its cursor.
pub(crate) fn set_text(entry: &gtk::Entry, text: &str) {
    if entry.text() != text {
        entry.set_text(text);
    }
}

/// Returns a grid of labels and fields.
pub(crate) fn grid() -> gtk::Grid {
    gtk::Grid::builder()
        .row_spacing(SPACING_PIXELS)
        .column_spacing(SPACING_PIXELS * 2)
        .build()
}

/// Returns a row of widgets.
pub(crate) fn row() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS)
}

/// Returns a column of widgets.
pub(crate) fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS)
}

/// Takes every widget out of `holder`.
pub(crate) fn clear(holder: &gtk::Box) {
    while let Some(child) = holder.first_child() {
        holder.remove(&child);
    }
}

/// Has `widget` named by `label` for a screen reader.
pub(crate) fn labelled_by(widget: &impl IsA<gtk::Accessible>, label: &impl IsA<gtk::Accessible>) {
    widget.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label
        .upcast_ref::<gtk::Accessible>(
    )])]);
}

/// Names `widget` `name` for a screen reader, where no label shows.
pub(crate) fn named(widget: &impl IsA<gtk::Accessible>, name: &str) {
    widget.update_property(&[gtk::accessible::Property::Label(name)]);
}

/// Gives `widget` the room round a window's edge.
pub(crate) fn set_margins(widget: &impl IsA<gtk::Widget>) {
    widget.set_margin_top(SPACING_PIXELS);
    widget.set_margin_bottom(SPACING_PIXELS);
    widget.set_margin_start(SPACING_PIXELS);
    widget.set_margin_end(SPACING_PIXELS);
}

/// Logs `said` once `window` has drawn what it holds now: what was just added
/// to it is laid out by then, so the keys that move the focus among the new
/// fields reach the ones they are meant for.
pub(crate) fn say_when_drawn(window: &gtk::Window, said: String) {
    let Some(clock) = window.frame_clock() else {
        tracing::debug!("{said}");
        return;
    };
    let handler = Rc::new(Cell::new(None));
    let once = Rc::clone(&handler);
    let drawn = clock.connect_after_paint(move |clock| {
        tracing::debug!("{said}");
        if let Some(drawn) = once.take() {
            clock.disconnect(drawn);
        }
    });
    handler.set(Some(drawn));
    window.queue_draw();
}

/// Returns the place in a drop-down of what is at `at` of its list; the
/// first if nothing is.
pub(crate) fn position(at: Option<usize>) -> u32 {
    at.and_then(|at| u32::try_from(at).ok()).unwrap_or(0)
}

/// Returns where in its list what a drop-down chose is.
pub(crate) fn index(selected: u32) -> Option<usize> {
    usize::try_from(selected).ok()
}
