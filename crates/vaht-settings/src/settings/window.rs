//! The Global settings window in GTK: where what differs by output is
//! chosen instead, the search, the form, and Save and Revert.
//!
//! [`SettingsWindow::show`] brings the window up to date with its
//! [`Settings`] after each change. The form's widgets are made anew only when
//! what they are made of changes (the search, or the tables of a setting that
//! holds them by name); otherwise each control is brought up to date in
//! place, so the focus and a field's cursor stay where they are.

mod desktop;
mod form;
mod screen;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;

use super::notifications::Notifications;
use super::state::{FormShape, Settings, problems_heading};
use crate::editing::bar::{self, ActionsBar};
use crate::link::{Command, Link as _, VahtLink};
use crate::notification_appearance::NotificationDaemon;
use crate::toolkit::{Toolkit, Wakeups};
use crate::widgets::{self, column, row, set_margins};
use desktop::DesktopRows;
use form::{Expanded, ShownSetting};
use screen::{BrightnessRow, NotificationsRow};

/// How wide the window opens, in pixels: wide enough for a page of
/// settings.
const WIDTH_PIXELS: i32 = 900;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 650;

/// How wide the search box is, in characters: room for a few words.
const SEARCH_CHARACTERS: i32 = 30;

/// What the desktop setup is, under its heading.
const SETUP_EXPLANATION: &str = "What vaht's desktop is made to work with, which vaht never \
                                 sets on its own: nothing here changes until its button is \
                                 pressed.";

/// What the line along the top says is chosen in the Output settings window,
/// not here.
const CHOSEN_ELSEWHERE: &str = "These settings have one value everywhere. What can differ by \
                                output, workspace and profile (layout, style, wallpaper, \
                                interface) is in the Output settings window.";

/// The Global settings window.
#[derive(Debug)]
pub struct SettingsWindow {
    /// What it holds and decides.
    state: RefCell<Settings<VahtLink>>,
    /// Whether it is being brought up to date, when the controls' own
    /// signals are not the person's doing.
    is_showing: Cell<bool>,
    /// The window.
    window: gtk::Window,
    /// The search box.
    search: gtk::SearchEntry,
    /// What vaht could not use of its configuration files.
    problems: gtk::Box,
    /// What the problems say, as shown.
    shown_problems: RefCell<Vec<String>>,
    /// Says the window waits for vaht.
    waiting: gtk::Label,
    /// The screen's brightness.
    brightness: BrightnessRow,
    /// The desktop setup vaht recommends, holding the next two.
    setup: gtk::Box,
    /// vaht's appearance for the notification daemons.
    notifications: NotificationsRow,
    /// The recommended GTK settings and nwg-look's exports.
    desktop: DesktopRows,
    /// Where the form's settings go.
    form: gtk::Box,
    /// What the form's widgets were made of.
    shape: RefCell<Option<FormShape>>,
    /// The form's controls, each with its setting.
    controls: RefCell<Vec<ShownSetting>>,
    /// Which sections the person opened or closed.
    expanded: Expanded,
    /// Save, Revert and the status.
    bar: ActionsBar,
}

impl SettingsWindow {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why GTK cannot start, or vaht cannot be reached.
    pub fn run() -> anyhow::Result<()> {
        let toolkit = Toolkit::start("vaht-settings")?;
        let wakeups = Wakeups::new();
        let link = VahtLink::connect(wakeups.waker())
            .map_err(|error| anyhow::anyhow!("vaht cannot be reached: {error}"))?;
        link.send(Command::Reload);
        let state = Settings::new(
            link,
            Notifications::new(NotificationDaemon::from_environment()),
        );
        let window = Self::new(state);
        let weak = Rc::downgrade(&window);
        wakeups.follow(move || {
            if let Some(window) = weak.upgrade() {
                window.change(Settings::take_updates);
            }
        });
        window.change(|_| {});
        toolkit.run(&window.window);
        Ok(())
    }

    /// Returns the window, holding `state`.
    fn new(state: Settings<VahtLink>) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("vaht Global Settings")
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        let search = widgets::search_field("Search names or words", SEARCH_CHARACTERS);
        let daemons = state.notifications().daemons().len();
        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let saving = Weak::clone(weak);
            let reverting = Weak::clone(weak);
            Self {
                state: RefCell::new(state),
                is_showing: Cell::new(false),
                window,
                search,
                problems: column(),
                shown_problems: RefCell::default(),
                waiting: widgets::dim("Waiting for vaht…"),
                brightness: BrightnessRow::new(weak),
                setup: column(),
                notifications: NotificationsRow::new(weak, daemons),
                desktop: DesktopRows::new(weak),
                form: column(),
                shape: RefCell::default(),
                controls: RefCell::default(),
                expanded: Expanded::default(),
                bar: ActionsBar::new(
                    "settings.toml",
                    move || changed(&saving, Settings::save),
                    move || changed(&reverting, Settings::revert),
                ),
            }
        });
        this.lay_out();
        this.connect();
        this
    }

    /// Puts the parts in the window.
    fn lay_out(self: &Rc<Self>) {
        let root = column();
        set_margins(&root);
        let elsewhere = row();
        let chosen_elsewhere = widgets::label(CHOSEN_ELSEWHERE);
        chosen_elsewhere.set_wrap(true);
        chosen_elsewhere.set_hexpand(true);
        elsewhere.append(&chosen_elsewhere);
        let output_settings = gtk::Button::builder()
            .label("Output settings…")
            .tooltip_text("Choose the style, wallpaper, interface and layout of each output")
            .valign(gtk::Align::Center)
            .build();
        let weak = self.weak();
        output_settings.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.state.borrow().open_output_settings();
            }
        });
        elsewhere.append(&output_settings);
        root.append(&elsewhere);
        let searching = row();
        searching.append(&self.search);
        root.append(&searching);
        root.append(&self.problems);
        let content = column();
        // Room for the scroll bar, which is drawn over the form.
        content.set_margin_end(widgets::INDENT_PIXELS);
        content.append(&self.waiting);
        content.append(self.brightness.widget());
        self.setup.append(&widgets::strong("Desktop setup"));
        self.setup.append(&widgets::dim(SETUP_EXPLANATION));
        // Its parts are set in under it, each with a heading of its own.
        for part in [self.notifications.widget(), self.desktop.widget()] {
            part.set_margin_start(widgets::INDENT_PIXELS);
            self.setup.append(part);
        }
        self.setup
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&self.setup);
        content.append(&self.form);
        root.append(
            &gtk::ScrolledWindow::builder()
                .child(&content)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(self.bar.widget());
        self.window.set_child(Some(&root));
    }

    /// Has the parts do what they say, and the window's keys.
    fn connect(self: &Rc<Self>) {
        let weak = self.weak();
        // GTK says the search changed once typing pauses.
        self.search.connect_search_changed(move |search| {
            let text = search.text();
            changed(&weak, |state| state.search(&text));
            if let Some(this) = weak.upgrade() {
                widgets::say_when_drawn(&this.window, format!("the search for {text:?} is shown"));
            }
        });
        bar::close_on_shortcut(&self.window);
        let weak = self.weak();
        bar::on_shortcut(&self.window, "<Control>s", move || {
            changed(&weak, Settings::save);
        });
        let search = self.search.downgrade();
        bar::on_shortcut(&self.window, "<Control>f", move || {
            if let Some(search) = search.upgrade() {
                search.grab_focus();
            }
        });
    }

    /// Returns a handle on the window that does not keep it open.
    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    /// Changes the state through `edit`, then shows it.
    ///
    /// It does nothing while the window is being brought up to date: what
    /// the controls signal then is the window's own doing.
    fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Settings<VahtLink>)) {
        if self.is_showing.get() {
            return;
        }
        edit(&mut self.state.borrow_mut());
        self.show();
    }

    /// Brings the window up to date with the state, and keeps the focus
    /// near where it was if the widget that had it is taken away.
    fn show(self: &Rc<Self>) {
        let mark = widgets::mark_focus(&self.window);
        self.show_parts();
        widgets::keep_focus(&self.window, &mark);
    }

    /// Brings each part of the window up to date with the state.
    fn show_parts(self: &Rc<Self>) {
        self.is_showing.set(true);
        let state = self.state.borrow();
        self.bar.show(state.status(), state.unsaved_count() > 0);
        self.show_problems(state.problems());
        let shape = state.form_shape();
        self.waiting.set_visible(!shape.has_form);
        widgets::set_text(&self.search, state.search_text());
        self.brightness.show(state.shown_brightness());
        self.notifications
            .show(state.notifications(), state.search_text());
        self.desktop.show(state.search_text());
        self.setup.set_visible(
            state.notifications().is_shown(state.search_text())
                || self.desktop.is_shown(state.search_text()),
        );
        if self.shape.borrow().as_ref() != Some(&shape) {
            self.make_form(&state);
            if shape.has_form {
                widgets::say_when_drawn(
                    &self.window,
                    format!(
                        "the settings vaht says are shown: {} controls",
                        self.controls.borrow().len()
                    ),
                );
            }
            self.shape.replace(Some(shape));
        }
        for shown in &*self.controls.borrow() {
            shown.show(&state);
        }
        drop(state);
        self.is_showing.set(false);
    }

    /// Makes the form's widgets anew, for what `state` says.
    fn make_form(self: &Rc<Self>, state: &Settings<VahtLink>) {
        let mut made = Vec::new();
        widgets::rebuild(&self.form, |holder| {
            if let Some(root) = state.root() {
                form::Making {
                    window: &self.weak(),
                    state,
                    expanded: &self.expanded,
                }
                .section(holder, root, &mut made);
            }
        });
        self.controls.replace(made);
    }

    /// Shows `problems`, if they are not shown already.
    fn show_problems(&self, problems: &[String]) {
        if *self.shown_problems.borrow() == problems {
            return;
        }
        widgets::clear(&self.problems);
        if !problems.is_empty() {
            let heading = widgets::problem(&problems_heading(problems));
            heading.add_css_class("heading");
            self.problems.append(&heading);
            for problem in problems {
                self.problems
                    .append(&widgets::problem(&format!("- {problem}")));
            }
            self.problems.append(&widgets::problem(
                "Edit the files named; vaht reloads them when they are saved.",
            ));
        }
        problems.clone_into(&mut self.shown_problems.borrow_mut());
    }
}

/// Changes the state of the window behind `window` through `edit`, if the
/// window is still open, and shows it.
fn changed(window: &Weak<SettingsWindow>, edit: impl FnOnce(&mut Settings<VahtLink>)) {
    if let Some(window) = window.upgrade() {
        window.change(edit);
    }
}
