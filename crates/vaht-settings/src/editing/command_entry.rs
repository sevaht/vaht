//! The fields for what a command does, in GTK.
//!
//! Command lines with the words that could finish the one being typed, or the
//! command as the file writes it. The window they are in holds the command
//! ([`CommandHost`]); [`CommandEntry`] writes what is typed into it, and makes
//! its fields anew when their number changes.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::bindings::{CommandDraft, Repeat};

use super::completion::Completion;
use crate::widgets::{column, entry, label, labelled_by, row};

/// How wide a command line's field is, in characters.
const LINE_CHARACTERS: i32 = 40;

/// How wide the field for a repeat's rate is, in characters.
const RATE_CHARACTERS: i32 = 8;

/// How many lines the field for another form of command shows.
const WRITTEN_LINES: i32 = 3;

/// How tall a line of that field is, in pixels, at GTK's own text size.
const WRITTEN_LINE_PIXELS: i32 = 20;

/// What differs between the places that take a command.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandFields<'text> {
    /// What the first command line is called: `Do`.
    pub(crate) name: &'text str,
    /// Whether the command may repeat while its key is held.
    pub(crate) can_repeat: bool,
}

/// Which of the fields is to have the focus once they are made anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandFocus {
    /// The command line at this place.
    Line(usize),
    /// The box that has it repeat.
    Repeat,
}

/// The window a command is edited in.
pub(crate) trait CommandHost: 'static {
    /// Changes the command through `edit`, as typing does.
    fn edit_command(&self, edit: &mut dyn FnMut(&mut CommandDraft));

    /// Changes the command's form through `edit` (a line added or taken
    /// away, repeating on or off): the fields are made anew, with `focus`
    /// having the focus.
    fn reshape_command(
        self: Rc<Self>,
        edit: &mut dyn FnMut(&mut CommandDraft),
        focus: CommandFocus,
    );

    /// The command line `line` is being typed: vaht is to be asked what
    /// could finish it.
    fn complete(self: Rc<Self>, line: &str);

    /// Enter was pressed in a one-line field.
    fn enter(self: Rc<Self>);
}

/// The words offered to finish a line, as shown.
#[derive(Debug, PartialEq, Eq)]
struct ShownOffer {
    /// Which line.
    line: usize,
    /// What it said.
    typed: String,
    /// The words.
    names: Vec<String>,
}

/// The fields of one command.
#[derive(Debug)]
pub(crate) struct CommandEntry {
    /// What holds them.
    root: gtk::Box,
    /// The fields of the command lines; none for the written form.
    lines: Vec<gtk::Entry>,
    /// The field of the written form, if it is written.
    written: Option<gtk::TextView>,
    /// The box that has it repeat, if it can.
    repeat: Option<gtk::CheckButton>,
    /// Which line was last typed in.
    typing: Rc<Cell<usize>>,
    /// The words offered to finish that line.
    offered: gtk::FlowBox,
    /// What they were offered for.
    shown_offer: RefCell<Option<ShownOffer>>,
}

impl CommandEntry {
    /// Returns the fields of `draft`, which `host` holds.
    pub(crate) fn new<H: CommandHost>(
        host: &Weak<H>,
        draft: &CommandDraft,
        fields: CommandFields<'_>,
    ) -> Self {
        let root = column();
        let offered = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(u32::MAX)
            .build();
        let mut made = Self {
            root,
            lines: Vec::new(),
            written: None,
            repeat: None,
            typing: Rc::default(),
            offered,
            shown_offer: RefCell::default(),
        };
        match draft {
            CommandDraft::Written(text) => made.written(host, text, fields),
            CommandDraft::Steps { steps, repeat } => {
                made.lines(host, steps, fields);
                if fields.can_repeat {
                    made.repeat(host, repeat.as_ref());
                }
            }
        }
        made
    }

    /// Returns what holds the fields, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns the field that has the focus first.
    pub(crate) fn first(&self) -> Option<gtk::Widget> {
        self.lines
            .first()
            .map(|line| line.clone().upcast())
            .or_else(|| self.written.clone().map(Cast::upcast))
    }

    /// Gives `focus` the focus.
    pub(crate) fn focus(&self, focus: CommandFocus) {
        match focus {
            CommandFocus::Line(at) => {
                if let Some(line) = self.lines.get(at).or_else(|| self.lines.last()) {
                    line.grab_focus();
                }
            }
            CommandFocus::Repeat => {
                if let Some(repeat) = &self.repeat {
                    repeat.grab_focus();
                }
            }
        }
    }

    /// Offers what `completion` has for the line last typed in; a word
    /// clicked finishes it.
    pub(crate) fn offer(&self, completion: &Completion) {
        let at = self.typing.get();
        let Some(line) = self.lines.get(at) else {
            return;
        };
        let typed = line.text().to_string();
        let offer = completion.offer(&typed);
        let names = offer.map(|offer| offer.names.to_vec()).unwrap_or_default();
        let shown = Some(ShownOffer {
            line: at,
            typed,
            names,
        });
        if *self.shown_offer.borrow() == shown {
            return;
        }
        self.shown_offer.replace(shown);
        while let Some(child) = self.offered.first_child() {
            self.offered.remove(&child);
        }
        let Some(offer) = offer else {
            return;
        };
        for name in offer.names {
            let button = gtk::Button::with_label(name);
            button.add_css_class("flat");
            let field = line.clone();
            let name = name.clone();
            button.connect_clicked(move |_| {
                // The field's own signal writes the line into the command.
                field.set_text(&CommandDraft::completed(&field.text(), &name));
                field.set_position(-1);
                field.grab_focus();
            });
            self.offered.append(&button);
        }
        if offer.is_more {
            self.offered.append(&crate::widgets::dim("…"));
        }
    }

    /// Adds the field of the written form, `text`.
    fn written<H: CommandHost>(&mut self, host: &Weak<H>, text: &str, fields: CommandFields<'_>) {
        let name = label(&format!("{} (as the file writes it):", fields.name));
        let view = gtk::TextView::builder().monospace(true).build();
        view.buffer().set_text(text);
        labelled_by(&view, &name);
        let weak = Weak::clone(host);
        view.buffer().connect_changed(move |buffer| {
            let typed = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            if let Some(host) = weak.upgrade() {
                host.edit_command(&mut |draft| {
                    if let CommandDraft::Written(text) = draft {
                        typed.clone_into(text);
                    }
                });
            }
        });
        self.root.append(&name);
        self.root.append(
            &gtk::ScrolledWindow::builder()
                .child(&view)
                .min_content_height(WRITTEN_LINES * WRITTEN_LINE_PIXELS)
                .has_frame(true)
                .build(),
        );
        self.written = Some(view);
    }

    /// Adds the fields of the command lines `steps`.
    fn lines<H: CommandHost>(
        &mut self,
        host: &Weak<H>,
        steps: &[String],
        fields: CommandFields<'_>,
    ) {
        let count = steps.len();
        for (at, step) in steps.iter().enumerate() {
            let line = row();
            let name = label(&if at == 0 {
                format!("{}:", fields.name)
            } else {
                "then:".to_owned()
            });
            let typing = entry(step, LINE_CHARACTERS);
            typing.set_placeholder_text(Some("close, or exec kitty"));
            typing.set_hexpand(true);
            labelled_by(&typing, &name);
            self.connect_line(host, &typing, at);
            line.append(&name);
            line.append(&typing);
            if count > 1 {
                let remove = gtk::Button::with_label("Remove command");
                let weak = Weak::clone(host);
                remove.connect_clicked(move |_| {
                    reshape(&weak, CommandFocus::Line(at.saturating_sub(1)), |draft| {
                        if let CommandDraft::Steps { steps, .. } = draft
                            && at < steps.len()
                        {
                            steps.remove(at);
                        }
                    });
                });
                line.append(&remove);
            }
            self.root.append(&line);
            self.lines.push(typing);
        }
        self.root.append(&self.offered);
        let add = gtk::Button::with_label("Add another command");
        add.set_halign(gtk::Align::Start);
        let weak = Weak::clone(host);
        add.connect_clicked(move |_| {
            reshape(&weak, CommandFocus::Line(count), |draft| {
                if let CommandDraft::Steps { steps, .. } = draft {
                    steps.push(String::new());
                }
            });
        });
        self.root.append(&add);
    }

    /// Has the field of the command line at `at` write into the command, ask
    /// what could finish it, and apply on Enter.
    fn connect_line<H: CommandHost>(&self, host: &Weak<H>, typing: &gtk::Entry, at: usize) {
        let weak = Weak::clone(host);
        let typed_in = Rc::clone(&self.typing);
        typing.connect_changed(move |typing| {
            let text = typing.text().to_string();
            typed_in.set(at);
            if let Some(host) = weak.upgrade() {
                host.edit_command(&mut |draft| {
                    if let CommandDraft::Steps { steps, .. } = draft
                        && let Some(step) = steps.get_mut(at)
                    {
                        text.clone_into(step);
                    }
                });
                host.complete(&text);
            }
        });
        let weak = Weak::clone(host);
        typing.connect_activate(move |_| {
            if let Some(host) = weak.upgrade() {
                host.enter();
            }
        });
    }

    /// Adds whether the command repeats while its key is held, and how
    /// fast, from `repeat`.
    fn repeat<H: CommandHost>(&mut self, host: &Weak<H>, repeat: Option<&Repeat>) {
        let line = row();
        let repeats = gtk::CheckButton::builder()
            .label("Repeat while held")
            .active(repeat.is_some())
            .build();
        let weak = Weak::clone(host);
        repeats.connect_toggled(move |repeats| {
            let is_on = repeats.is_active();
            reshape(&weak, CommandFocus::Repeat, |draft| {
                if let CommandDraft::Steps { repeat, .. } = draft {
                    *repeat = is_on.then(Repeat::default);
                }
            });
        });
        line.append(&repeats);
        if let Some(repeat) = repeat {
            let name = label("times a second:");
            let rate = entry(&repeat.rate, RATE_CHARACTERS);
            rate.set_placeholder_text(Some("keyboard's"));
            labelled_by(&rate, &name);
            let weak = Weak::clone(host);
            rate.connect_changed(move |rate| {
                let text = rate.text().to_string();
                if let Some(host) = weak.upgrade() {
                    host.edit_command(&mut |draft| {
                        if let CommandDraft::Steps {
                            repeat: Some(repeat),
                            ..
                        } = draft
                        {
                            text.clone_into(&mut repeat.rate);
                        }
                    });
                }
            });
            let weak = Weak::clone(host);
            rate.connect_activate(move |_| {
                if let Some(host) = weak.upgrade() {
                    host.enter();
                }
            });
            line.append(&name);
            line.append(&rate);
        }
        self.root.append(&line);
        self.repeat = Some(repeats);
    }
}

/// Changes the command's form through `edit`, if its window is still open,
/// with `focus` having the focus after.
fn reshape<H: CommandHost>(
    host: &Weak<H>,
    focus: CommandFocus,
    mut edit: impl FnMut(&mut CommandDraft),
) {
    if let Some(host) = host.upgrade() {
        host.reshape_command(&mut edit, focus);
    }
}
