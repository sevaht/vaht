//! Small GTK pieces vaht's windows build their fields from, so each looks
//! and reads the same.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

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

/// The room above a [`group`]'s heading, in pixels.
const GROUP_PIXELS: i32 = SPACING_PIXELS * 2;

/// Returns the heading of a group of settings, called `title`, with room above
/// it.
pub(crate) fn group(title: &str) -> gtk::Label {
    let heading = strong(title);
    heading.set_margin_top(GROUP_PIXELS);
    heading
}

/// How much room there is above a [`section`]'s line, and below it, in pixels.
const SECTION_PIXELS: i32 = SPACING_PIXELS * 4;

/// GTK's class of a section's title.
const SECTION_TITLE_CLASS: &str = "title-4";

/// Returns what begins a section of a tab, called `title`: a line across with
/// room around it, then the title.
pub(crate) fn section(title: &str) -> gtk::Box {
    section_titled(&label(title))
}

/// Returns the title of a tab's first section, called `title`: as large as
/// those a [`section`] begins with, without the line that parts it from others.
pub(crate) fn first_section(title: &str) -> gtk::Label {
    let heading = label(title);
    heading.add_css_class(SECTION_TITLE_CLASS);
    heading
}

/// Returns what begins a section of a tab, as [`section`], whose title is
/// `title`, which can change.
pub(crate) fn section_titled(title: &gtk::Label) -> gtk::Box {
    let section = column();
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    line.set_margin_top(SECTION_PIXELS);
    line.set_margin_bottom(SECTION_PIXELS);
    section.append(&line);
    title.add_css_class(SECTION_TITLE_CLASS);
    section.append(title);
    section
}

/// Returns a label of `words` saying what went wrong.
pub(crate) fn problem(words: &str) -> gtk::Label {
    let label = label(words);
    label.set_wrap(true);
    label.add_css_class("error");
    label
}

/// Returns a search field `characters` wide whose hint, `hint`, says what
/// it searches, and which is its name for a screen reader too: the magnifier
/// in it stands for a label.
///
/// Escape empties it.
pub(crate) fn search_field(hint: &str, characters: i32) -> gtk::SearchEntry {
    let field = gtk::SearchEntry::builder().placeholder_text(hint).build();
    field.set_width_chars(characters);
    named(&field, hint);
    field.connect_stop_search(|field| field.set_text(""));
    field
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
pub(crate) fn set_text(entry: &impl IsA<gtk::Editable>, text: &str) {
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

/// How many widgets a [`flow`] puts in a line at most.
///
/// GTK's flow box does work for every place a line may have each time it is
/// sized: with no bound, the taskbar buttons' list held the first showing of
/// the Output settings window's Interface tab up for a second.
const MOST_IN_A_LINE: u32 = 16;

/// Returns a row of widgets that goes on in more lines when the window is
/// narrow; none of them is picked by being clicked.
pub(crate) fn flow() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(MOST_IN_A_LINE)
        .build()
}

/// Takes every widget out of `holder`.
pub(crate) fn clear(holder: &gtk::Box) {
    while let Some(child) = holder.first_child() {
        holder.remove(&child);
    }
}

/// Has `widget` named by `label` for a screen reader.
pub(crate) fn labeled_by(widget: &impl IsA<gtk::Accessible>, label: &impl IsA<gtk::Accessible>) {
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

/// Logs `said` once `drawn`, a window or a popover, has drawn what it holds
/// now: what was just added to it is laid out by then, so the keys that move
/// the focus among the new fields reach the ones they are meant for. One not
/// shown yet says it once it is first drawn.
pub(crate) fn say_when_drawn(drawn: &impl IsA<gtk::Widget>, said: String) {
    let drawn = drawn.upcast_ref::<gtk::Widget>();
    let Some(clock) = drawn.frame_clock() else {
        let handler = Rc::new(Cell::new(None));
        let once = Rc::clone(&handler);
        let realized = drawn.connect_realize(move |drawn| {
            if let Some(realized) = once.take() {
                drawn.disconnect(realized);
            }
            say_when_drawn(drawn, said.clone());
        });
        handler.set(Some(realized));
        return;
    };
    let handler = Rc::new(Cell::new(None));
    let once = Rc::clone(&handler);
    let painted = clock.connect_after_paint(move |clock| {
        tracing::debug!("{said}");
        if let Some(painted) = once.take() {
            clock.disconnect(painted);
        }
    });
    handler.set(Some(painted));
    drawn.queue_draw();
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

/// One entry of a [`ChoiceList`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Choice<T> {
    /// What choosing it chooses.
    pub(crate) value: T,
    /// What the list says of it.
    pub(crate) title: String,
    /// The heading it is listed under, in a list of headings; entries under
    /// the same one are next to each other.
    pub(crate) section: Option<String>,
}

impl<T> Choice<T> {
    /// Returns an entry of `value`, saying `title`, under no heading.
    pub(crate) fn of(value: T, title: impl Into<String>) -> Self {
        Self {
            value,
            title: title.into(),
            section: None,
        }
    }
}

/// What a [`ChoiceList`] lists, as shown, shared with the signal that tells
/// what is chosen.
type Listed<T> = Rc<RefCell<Vec<Choice<T>>>>;

/// Where each heading of a list begins, with what it says.
type Headings = Rc<RefCell<Vec<(u32, String)>>>;

/// A drop-down of values, each with its title, which tells what the person
/// chooses.
///
/// [`ChoiceList::show`] brings it up to date, making its entries anew only
/// when they change, so it stays open and keeps its place otherwise.
#[derive(Debug)]
pub(crate) struct ChoiceList<T> {
    /// The drop-down.
    drop_down: gtk::DropDown,
    /// What it lists.
    listed: Listed<T>,
    /// Where each heading begins, with what it says, for a list of headings.
    headings: Option<Headings>,
    /// The entry [`ChoiceList::show`] last chose.
    shown: Rc<Cell<u32>>,
}

impl<T: Clone + PartialEq + 'static> ChoiceList<T> {
    /// Returns an empty list, which calls `chosen` with what the person
    /// chooses.
    pub(crate) fn new(chosen: impl Fn(T) + 'static) -> Self {
        Self::made(chosen, false)
    }

    /// Returns an empty list whose entries are under headings, which calls
    /// `chosen` with what the person chooses.
    pub(crate) fn with_headings(chosen: impl Fn(T) + 'static) -> Self {
        Self::made(chosen, true)
    }

    /// Returns an empty list, with headings if `has_headings`.
    fn made(chosen: impl Fn(T) + 'static, has_headings: bool) -> Self {
        let drop_down = gtk::DropDown::builder().build();
        let listed: Listed<T> = Rc::default();
        let shown = Rc::new(Cell::new(gtk::INVALID_LIST_POSITION));
        let shared = Rc::clone(&listed);
        let showing = Rc::clone(&shown);
        drop_down.connect_selected_notify(move |drop_down| {
            // GTK can say so of the entry `show` chose after `show` is over,
            // while what is shown still waits for vaht to confirm the
            // person's choice: taken as theirs, that would undo it.
            if drop_down.selected() == showing.get() {
                return;
            }
            let picked = index(drop_down.selected())
                .and_then(|at| shared.borrow().get(at).map(|choice| choice.value.clone()));
            if let Some(picked) = picked {
                chosen(picked);
            }
        });
        let headings = has_headings.then(|| {
            let headings: Rc<RefCell<Vec<(u32, String)>>> = Rc::default();
            drop_down.set_header_factory(Some(&heading_factory(&headings)));
            headings
        });
        Self {
            drop_down,
            listed,
            headings,
            shown,
        }
    }

    /// Returns the drop-down, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::DropDown {
        &self.drop_down
    }

    /// Lists `choices`, `selected` chosen; nothing is chosen if it is not
    /// among them.
    pub(crate) fn show(&self, choices: Vec<Choice<T>>, selected: &T) {
        let at = choices
            .iter()
            .position(|choice| choice.value == *selected)
            .and_then(|at| u32::try_from(at).ok())
            .unwrap_or(gtk::INVALID_LIST_POSITION);
        self.shown.set(at);
        if *self.listed.borrow() != choices {
            let titles = |choices: &[Choice<T>]| -> Vec<String> {
                choices.iter().map(|choice| choice.title.clone()).collect()
            };
            // The new entries are known before the drop-down says one is
            // chosen.
            self.listed.replace(choices);
            let listed = self.listed.borrow();
            match &self.headings {
                None => {
                    let titles = titles(&listed);
                    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
                    self.drop_down
                        .set_model(Some(&gtk::StringList::new(&titles)));
                }
                Some(headings) => {
                    let sections = gio::ListStore::new::<gtk::StringList>();
                    let mut starts = Vec::new();
                    let mut start = 0;
                    for run in listed.chunk_by(|one, other| one.section == other.section) {
                        let titles = titles(run);
                        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
                        sections.append(&gtk::StringList::new(&titles));
                        starts.push((start, run[0].section.clone().unwrap_or_default()));
                        start += u32::try_from(run.len()).unwrap_or(u32::MAX);
                    }
                    headings.replace(starts);
                    self.drop_down
                        .set_model(Some(&gtk::FlattenListModel::new(Some(sections))));
                }
            }
        }
        self.drop_down.set_selected(at);
    }
}

/// Returns what makes the heading of each run of entries of a list, from
/// where each begins and what it says in `headings`.
fn heading_factory(headings: &Rc<RefCell<Vec<(u32, String)>>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, header| {
        if let Some(header) = header.downcast_ref::<gtk::ListHeader>() {
            let label = label("");
            label.add_css_class("dim-label");
            header.set_child(Some(&label));
        }
    });
    let headings = Rc::clone(headings);
    factory.connect_bind(move |_, header| {
        let Some(header) = header.downcast_ref::<gtk::ListHeader>() else {
            return;
        };
        let words = headings
            .borrow()
            .iter()
            .find(|(start, _)| *start == header.start())
            .map(|(_, words)| words.clone())
            .unwrap_or_default();
        if let Some(label) = header.child().and_downcast::<gtk::Label>() {
            label.set_label(&words);
            label.set_visible(!words.is_empty());
        }
    });
    factory
}

/// The prefix of the names [`name`] gives, by which the focus is found
/// again after its widget is made anew.
const NAME_PREFIX: &str = "vaht-";

/// Names `widget` `name`, so a rebuild by [`rebuild`] gives the focus back to
/// the widget of the same name.
pub(crate) fn name(widget: &impl IsA<gtk::Widget>, name: &str) {
    widget.set_widget_name(&format!("{NAME_PREFIX}{name}"));
}

/// Makes what `holder` holds anew through `build`.
///
/// If a widget [`name`]d in it had the focus, the one of the same name has it
/// after, a field with its cursor where it was. If the focus was in it and no
/// such widget is made, its first widget that takes the focus has it, or else
/// the window: GTK would leave it on a widget taken away, then give it to one
/// of its own choosing (upstream.md, issue 22).
pub(crate) fn rebuild(holder: &gtk::Box, build: impl FnOnce(&gtk::Box)) {
    let had_focus = has_focus_within(holder);
    let focused = focused_name(holder);
    clear(holder);
    build(holder);
    let named = focused.and_then(|(name, cursor)| Some((named_within(holder, &name)?, cursor)));
    let Some((widget, cursor)) = named else {
        if had_focus
            && !holder.child_focus(gtk::DirectionType::TabForward)
            && let Some(root) = holder.root()
        {
            root.set_focus(None::<&gtk::Widget>);
        }
        return;
    };
    match widget.downcast_ref::<gtk::Entry>() {
        Some(entry) => {
            entry.grab_focus_without_selecting();
            if let Some(cursor) = cursor {
                entry.set_position(cursor);
            }
        }
        None => {
            widget.grab_focus();
        }
    }
}

/// Logs each widget of `window` that gets the focus, by the [`name`] it or the
/// nearest widget holding it has, or else by its type.
pub(crate) fn log_focus(window: &gtk::Window) {
    window.connect_focus_widget_notify(|window| {
        let Some(focus) = GtkWindowExt::focus(window) else {
            return;
        };
        let named = std::iter::successors(Some(focus.clone()), WidgetExt::parent)
            .map(|widget| widget.widget_name())
            .find(|name| name.starts_with(NAME_PREFIX));
        let name = named.unwrap_or_else(|| focus.widget_name());
        tracing::debug!("the focus is on {name}");
    });
}

/// Where a window's focus was: the widget that had it, then each widget
/// holding it, out to the window.
#[derive(Debug)]
pub(crate) struct FocusMark(Vec<gtk::Widget>);

/// Returns where `window`'s focus is now, for [`keep_focus`] after the
/// window changes.
pub(crate) fn mark_focus(window: &gtk::Window) -> FocusMark {
    let mut held = Vec::new();
    let mut at = GtkWindowExt::focus(window);
    while let Some(widget) = at {
        at = widget.parent();
        held.push(widget);
    }
    FocusMark(held)
}

/// Puts `window`'s focus back near where `mark` says it was, if the widget
/// that had it is gone, hidden or made insensitive: on the first widget that
/// takes the focus in the nearest holder still shown.
///
/// GTK would leave the focus on a widget taken away until its next frame,
/// losing the keys typed meanwhile, and then give it to a widget of its
/// choosing, which a scrolled window scrolls to (upstream.md, issue 22).
pub(crate) fn keep_focus(window: &gtk::Window, mark: &FocusMark) {
    // A widget made insensitive, as Remove with nothing left to remove,
    // takes no key either.
    let is_shown_in_window = |widget: &gtk::Widget| {
        widget.is_mapped()
            && widget.is_sensitive()
            && widget
                .root()
                .is_some_and(|root| root == *window.upcast_ref::<gtk::Root>())
    };
    if GtkWindowExt::focus(window).is_some_and(|focus| is_shown_in_window(&focus)) {
        return;
    }
    // A holder takes the focus forward from a focus inside it, which the
    // widget taken away still is: from nothing, it starts at its first.
    GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
    for holder in mark.0.iter().skip(1) {
        if is_shown_in_window(holder) && holder.child_focus(gtk::DirectionType::TabForward) {
            say_when_drawn(
                window,
                "the focus is moved near a widget taken away".to_owned(),
            );
            return;
        }
    }
}

/// Returns the name of the widget in `holder` that has the focus or holds
/// it, with where a field's cursor is.
fn focused_name(holder: &gtk::Box) -> Option<(glib::GString, Option<i32>)> {
    let focus = holder.root().and_then(|root| RootExt::focus(&root))?;
    let mut at = Some(focus);
    while let Some(widget) = at {
        if widget == *holder.upcast_ref::<gtk::Widget>() {
            return None;
        }
        let name = widget.widget_name();
        if name.starts_with(NAME_PREFIX) {
            let cursor = widget
                .downcast_ref::<gtk::Entry>()
                .map(EditableExt::position);
            return Some((name, cursor));
        }
        at = widget.parent();
    }
    None
}

/// Returns the widget in `holder` named `name`.
fn named_within(holder: &impl IsA<gtk::Widget>, name: &str) -> Option<gtk::Widget> {
    let mut child = holder.first_child();
    while let Some(widget) = child {
        if widget.widget_name() == name {
            return Some(widget);
        }
        if let Some(found) = named_within(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// Has `entry` call `left` with what it says when Enter is pressed in it or
/// the focus leaves it: what is typed is taken then, not at each key.
pub(crate) fn on_entered(entry: &gtk::Entry, left: impl Fn(String) + 'static) {
    let left = Rc::new(left);
    let entered = Rc::clone(&left);
    entry.connect_activate(move |entry| entered(entry.text().to_string()));
    let focus = gtk::EventControllerFocus::new();
    let weak = entry.downgrade();
    focus.connect_leave(move |_| {
        if let Some(entry) = weak.upgrade() {
            left(entry.text().to_string());
        }
    });
    entry.add_controller(focus);
}

/// Sets the text of `entry` to `text` unless the person is typing in it.
pub(crate) fn show_text(entry: &gtk::Entry, text: &str) {
    if !has_focus_within(entry) {
        set_text(entry, text);
    }
}

/// Shows `label` with `words`, or hides it for none.
pub(crate) fn show_words(label: &gtk::Label, words: Option<&str>) {
    label.set_visible(words.is_some());
    label.set_label(words.unwrap_or_default());
}

/// Returns a list beside what edits it, the list `width` pixels wide at
/// first, as the windows that edit lists lay them out.
///
/// The list keeps its width as the window grows, and never gets narrower
/// than it needs.
pub(crate) fn list_beside(
    list: &impl IsA<gtk::Widget>,
    editor: &impl IsA<gtk::Widget>,
    width: i32,
) -> gtk::Paned {
    gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(list)
        .end_child(editor)
        .position(width)
        .shrink_start_child(false)
        .resize_start_child(false)
        .vexpand(true)
        .build()
}

/// How far a line that belongs to the one above it is set in, in pixels.
pub(crate) const INDENT_PIXELS: i32 = SPACING_PIXELS * 3;

/// Returns a row of a label of `name`, then `control`, which it names.
pub(crate) fn labeled(name: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let line = row();
    let label = label(name);
    labeled_by(control.upcast_ref::<gtk::Widget>(), &label);
    line.append(&label);
    line.append(control);
    line
}

/// Returns `color` as GTK draws it.
pub(crate) fn rgba(color: vaht_ipc::Color) -> gtk::gdk::RGBA {
    let channel = |byte: u8| f32::from(byte) / f32::from(u8::MAX);
    gtk::gdk::RGBA::new(
        channel(color.red),
        channel(color.green),
        channel(color.blue),
        channel(color.alpha),
    )
}

/// Returns the opaque color of `rgba`, as GTK chose it.
pub(crate) fn opaque_color_of(rgba: &gtk::gdk::RGBA) -> vaht_ipc::Color {
    let channel = |part: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a channel is clamped between 0 and 1, so the byte is in range"
        )]
        let byte = (part.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8;
        byte
    };
    vaht_ipc::Color::rgb(
        channel(rgba.red()),
        channel(rgba.green()),
        channel(rgba.blue()),
    )
}
