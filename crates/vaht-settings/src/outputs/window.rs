//! The Output settings window in GTK.
//!
//! Along the top is the profile being edited. Then come the picture of the
//! outputs with their wallpapers, and tabs of what can be set of the output
//! selected, of the style, of the wallpapers, of the interface variants and of
//! the profile. Along the bottom are the buttons that apply, save and revert.
//!
//! [`OutputsWindow::show`] brings the window up to date with its [`Outputs`]
//! after each change, touching only what changed, so the focus and the cursor
//! stay where they are.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::prelude::*;

use super::link::{Command, Link as _, VahtLink};
use super::picture::{Drawn, Gesture, OutputPicture};
use super::state::{Closing, Outputs, Tab};
use super::thumbnails::Thumbnails;
use crate::appearance::SPACING_PIXELS;
use crate::editing::Question;
use crate::editing::bar;
use crate::toolkit::{Toolkit, Wakeups};
use crate::widgets::set_margins;
use bottom_bar::BottomBar;
use computers::ComputersList;
use interface_tab::InterfaceTab;
use layout_tab::LayoutTab;
use profile_tab::ProfileTab;
use prompts::{ClosingPrompt, KeepPrompt};
use style_tab::StyleTab;
use top_bar::TopBar;
use wallpaper_tab::WallpaperTab;

mod bottom_bar;
mod computers;
mod interface_tab;
mod interface_variant_editor;
mod layout_tab;
mod own_mark;
mod profile_tab;
mod prompts;
mod scope_list;
mod scoped;
mod style_options;
mod style_tab;
mod style_variant_editor;
mod taskbar_buttons;
mod top_bar;
mod used_on;
mod variant_assignment;
mod variant_head;
mod wallpaper_tab;

/// How wide the window opens, in pixels.
const WIDTH_PIXELS: i32 = 980;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 860;

/// How long the window waits, before it is first shown, for vaht to say how
/// things are.
///
/// Long enough for an answer, too short to be felt.
const FIRST_READING_WAIT: Duration = Duration::from_millis(100);

/// How long it then waits, at most, for vaht to paint the frames around the
/// outputs, so they are there from the first.
///
/// vaht paints one in a few milliseconds; the rest is for a busy machine.
const FIRST_FRAMES_WAIT: Duration = Duration::from_millis(400);

/// How wide the picture of the outputs is as the window opens: as the window,
/// but for its margins and the room for the scroll bar, in pixels.
const PICTURE_WIDTH_PIXELS: i32 = WIDTH_PIXELS - SPACING_PIXELS * 4;

/// What the picture of the outputs is styled by, above a style's colors: the
/// tiles over the outputs outline the one selected in the accent, outside its
/// edge so its frame shows whole, and dash one not connected. The picture's own
/// color is the accent, for its "own" tags.
const PICTURE_STYLE: &str = "
outputpicture { background-color: alpha(black, 0.25); border-radius: 4px;
  color: @theme_selected_bg_color; }
outputpicture > .output { border: 1px solid alpha(gray, 0.6); border-radius: 4px; }
outputpicture > .output:hover { background-color: alpha(white, 0.06); }
outputpicture > .output.framed { border-color: transparent; border-radius: 0; }
outputpicture > .output.outlined { border-color: transparent;
  box-shadow: 0 0 0 2px @theme_selected_bg_color; }
outputpicture > .output.missing { border: 1px dashed alpha(white, 0.7); }
outputpicture > .output:focus-visible { outline: 2px solid alpha(white, 0.9); outline-offset: 3px; }
";

/// The Output settings window.
pub struct OutputsWindow {
    /// What it holds and decides.
    state: RefCell<Outputs<VahtLink>>,
    /// Whether it is being brought up to date, when the controls' own
    /// signals are not the person's doing.
    is_showing: Cell<bool>,
    /// The window.
    window: gtk::Window,
    /// The wallpapers painted small.
    thumbnails: RefCell<Thumbnails>,
    /// The profile being edited.
    top: TopBar,
    /// The picture of the outputs.
    picture: OutputPicture,
    /// The tabs.
    notebook: gtk::Notebook,
    /// The Layout tab.
    layout: LayoutTab,
    /// The Style tab.
    style: StyleTab,
    /// The Wallpaper tab.
    wallpaper: WallpaperTab,
    /// The Interface tab.
    interface: InterfaceTab,
    /// The Profile tab.
    profile: ProfileTab,
    /// Apply, Revert and Save.
    bottom: BottomBar,
    /// Asks whether to keep what was tried.
    keep: KeepPrompt,
    /// Asks what to do with the changes not saved before closing.
    closing: ClosingPrompt,
    /// Lists the computers, while that is asked for.
    computers: ComputersList,
    /// What the window last logged it shows, so it logs each once.
    said: RefCell<Option<String>>,
}

impl std::fmt::Debug for OutputsWindow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OutputsWindow")
            .finish_non_exhaustive()
    }
}

impl OutputsWindow {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why GTK cannot start, or vaht cannot be reached.
    pub fn run() -> anyhow::Result<()> {
        let toolkit = Toolkit::start("vaht-outputs")?;
        let wakeups = Wakeups::new();
        let link = VahtLink::connect(wakeups.waker())
            .map_err(|error| anyhow::anyhow!("vaht cannot be reached: {error}"))?;
        link.send(Command::Reload);
        // What vaht says first, with the wallpapers it painted, shows in the
        // window's first frame; past the wait it arrives as it can.
        let deadline = Instant::now() + FIRST_READING_WAIT;
        let mut first = Vec::new();
        while let Some(update) = link.wait(deadline) {
            let is_reading = matches!(update, super::link::Update::Reading(_));
            first.push(update);
            if is_reading {
                break;
            }
        }
        let mut state = Outputs::new(link);
        for update in first {
            state.take(update);
        }
        let window = Self::new(state, Thumbnails::new(wakeups.waker()));
        window.wait_for_frames(Instant::now() + FIRST_FRAMES_WAIT);
        let weak = Rc::downgrade(&window);
        wakeups.follow(move || {
            if let Some(window) = weak.upgrade() {
                window.change(Outputs::take_updates);
            }
        });
        window.change(|_| {});
        toolkit.run(&window.window);
        Ok(())
    }

    /// Asks for the frames around the outputs, and waits until `deadline` for
    /// them.
    ///
    /// It must be called before the wakeups are followed: they change the
    /// window too.
    fn wait_for_frames(&self, deadline: Instant) {
        // The first frames tell how large the picture has to be for them, and
        // the second are painted for that.
        for _ in 0..2 {
            self.ask_for_what_is_shown(&mut self.state.borrow_mut());
            while self.state.borrow().awaits_frames() {
                let update = self.state.borrow().wait(deadline);
                let Some(update) = update else {
                    return;
                };
                self.state.borrow_mut().take(update);
            }
        }
    }

    /// Returns the window, holding `state`, drawing wallpapers with
    /// `thumbnails`.
    fn new(state: Outputs<VahtLink>, thumbnails: Thumbnails) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("vaht Output Settings")
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        crate::widgets::log_focus(&window);
        let style = gtk::CssProvider::new();
        style.load_from_string(PICTURE_STYLE);
        gtk::style_context_add_provider_for_display(
            &WidgetExt::display(&window),
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 2,
        );
        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let gestured = Weak::clone(weak);
            Self {
                state: RefCell::new(state),
                is_showing: Cell::new(false),
                top: TopBar::new(weak, &window),
                picture: OutputPicture::new(PICTURE_WIDTH_PIXELS, move |gesture| {
                    changed(&gestured, |state| match gesture {
                        Gesture::Select(connector) => state.select_output(&connector),
                        Gesture::Arrange(arrangement) => state.arrange(|now| *now = arrangement),
                    });
                }),
                notebook: gtk::Notebook::new(),
                layout: LayoutTab::new(weak),
                style: StyleTab::new(weak),
                wallpaper: WallpaperTab::new(weak),
                interface: InterfaceTab::new(weak),
                profile: ProfileTab::new(weak, &window),
                bottom: BottomBar::new(weak),
                keep: KeepPrompt::new(weak, &window),
                closing: ClosingPrompt::new(weak, &window),
                computers: ComputersList::new(weak, &window),
                thumbnails: RefCell::new(thumbnails),
                said: RefCell::default(),
                window,
            }
        });
        this.lay_out();
        this.connect();
        this
    }

    /// Puts the parts in the window.
    fn lay_out(&self) {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        set_margins(&root);
        root.append(self.top.widget());
        let middle = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        // Room for the scroll bar, which is drawn over what it scrolls.
        middle.set_margin_end(SPACING_PIXELS * 2);
        middle.append(&self.picture);
        for (tab, page) in self.pages() {
            set_margins(page);
            // A notebook is as tall as its tallest page, hidden or not, but a
            // hidden widget is no size: each page sits in a holder that stays
            // shown for its tab, and only the shown tab's page is shown.
            let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            holder.append(page);
            self.notebook
                .append_page(&holder, Some(&gtk::Label::new(Some(tab.title()))));
        }
        middle.append(&self.notebook);
        root.append(
            &gtk::ScrolledWindow::builder()
                .child(&middle)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(self.bottom.widget());
        self.window.set_child(Some(&root));
    }

    /// Returns each tab's page.
    fn pages(&self) -> [(Tab, &gtk::Box); 5] {
        [
            (Tab::Layout, self.layout.widget()),
            (Tab::Style, self.style.widget()),
            (Tab::Wallpaper, self.wallpaper.widget()),
            (Tab::Interface, self.interface.widget()),
            (Tab::Profile, self.profile.widget()),
        ]
    }

    /// Has the parts do what they say, and the window's keys.
    fn connect(self: &Rc<Self>) {
        // The frames around the outputs are painted for the size they have.
        let weak = Rc::downgrade(self);
        self.picture.connect_resized(move || changed(&weak, |_| {}));
        let weak = Rc::downgrade(self);
        self.notebook.connect_switch_page(move |_, _, page| {
            let tab = usize::try_from(page)
                .ok()
                .and_then(|page| Tab::ALL.get(page).copied());
            if let Some(tab) = tab {
                changed(&weak, |state| state.show_tab(tab));
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            let Some(this) = weak.upgrade() else {
                return gtk::glib::Propagation::Proceed;
            };
            let may_close = this.state.borrow_mut().ask_to_close();
            if may_close {
                gtk::glib::Propagation::Proceed
            } else {
                this.show();
                gtk::glib::Propagation::Stop
            }
        });
        bar::close_on_shortcut(&self.window);
        let weak = Rc::downgrade(self);
        bar::on_shortcut(&self.window, "<Control>s", move || {
            changed(&weak, Outputs::save);
        });
        let back = Tab::ALL.len() - 1;
        for (shortcut, steps) in [
            ("<Control>Tab", 1),
            ("<Control>Page_Down", 1),
            ("<Control><Shift>ISO_Left_Tab", back),
            ("<Control>Page_Up", back),
        ] {
            let weak = Rc::downgrade(self);
            bar::on_shortcut_first(&self.window, shortcut, move || {
                changed(&weak, |state| state.show_tab(state.tab().after(steps)));
            });
        }
    }

    /// Returns the window, for the dialogs it opens.
    pub(super) const fn gtk_window(&self) -> &gtk::Window {
        &self.window
    }

    /// Asks whether to delete the selected profile, and does if so.
    pub(super) fn ask_to_delete(self: &Rc<Self>) {
        let Some(name) = self.state.borrow().selected_name().map(str::to_owned) else {
            return;
        };
        let weak = Rc::downgrade(self);
        let headline = format!("Delete profile \"{name}\"?");
        bar::confirm(
            &self.window,
            &Question {
                headline: &headline,
                consequence: "It is taken out of outputs.toml now; there is no undoing it.",
                yes: "Delete",
                no: "Keep it",
            },
            move |is_meant| {
                if is_meant {
                    changed(&weak, Outputs::delete_selected);
                }
            },
        );
    }

    /// Changes the state through `edit`, then shows it.
    ///
    /// It does nothing while the window is being brought up to date: what
    /// the controls signal then is the window's own doing.
    pub(super) fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Outputs<VahtLink>)) {
        if self.is_showing.get() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            edit(&mut state);
            self.ask_for_what_is_shown(&mut state);
        }
        self.show();
    }

    /// Asks vaht for what `state` shows and lacks: the options of the styles,
    /// and the frames around the outputs.
    fn ask_for_what_is_shown(&self, state: &mut Outputs<VahtLink>) {
        state.ask_for_shown_options();
        let arrangement = state.model().arrangement();
        self.picture
            .make_room(arrangement, &state.complete_places());
        let places = self.picture.frame_places(arrangement);
        state.ask_for_frames(&places, self.picture.pixel_scale());
    }

    /// Brings the window up to date with the state, and keeps the focus
    /// near where it was if the widget that had it is taken away.
    fn show(self: &Rc<Self>) {
        let mark = crate::widgets::mark_focus(&self.window);
        self.show_parts();
        crate::widgets::keep_focus(&self.window, &mark);
    }

    /// Brings each part of the window up to date with the state.
    fn show_parts(self: &Rc<Self>) {
        self.is_showing.set(true);
        let news = self.state.borrow_mut().take_thumbnail_news();
        {
            let mut thumbnails = self.thumbnails.borrow_mut();
            if news.is_stale {
                thumbnails.forget();
            }
            for preview in news.previews {
                thumbnails.offer(preview.wallpaper, preview.output_pixels, preview.image);
            }
        }
        let state = self.state.borrow();
        self.top.show(&state);
        self.show_picture(&state);
        let page = u32::try_from(state.tab().index()).ok();
        if self.notebook.current_page() != page {
            self.notebook.set_current_page(page);
        }
        for (tab, page) in self.pages() {
            page.set_visible(tab == state.tab());
        }
        match state.tab() {
            Tab::Layout => self.layout.show(&state),
            Tab::Style => self.style.show(&state),
            Tab::Wallpaper => self.wallpaper.show(&state),
            Tab::Interface => self.interface.show(&state),
            Tab::Profile => self.profile.show(&state),
        }
        self.bottom.show(&state);
        self.keep.show(self, &state);
        self.closing.show(&state);
        self.computers.show(&state);
        self.say_shown(&state);
        let is_leaving = *state.closing() == Closing::Leaving;
        drop(state);
        self.is_showing.set(false);
        if is_leaving {
            self.window.close();
        }
    }

    /// Logs what the window shows once it is drawn, when that changes: the
    /// tab, or a question over it.
    fn say_shown(&self, state: &Outputs<VahtLink>) {
        if !state.is_read() {
            return;
        }
        let (said, drawn_in) = if state.seconds_to_keep(Instant::now()).is_some() {
            ("the outputs wait to be kept".to_owned(), self.keep.window())
        } else if matches!(state.closing(), Closing::Asking { .. }) {
            (
                "closing asks what to do with the changes".to_owned(),
                self.closing.window(),
            )
        } else if state.lists_computers() {
            (
                "the computers are listed".to_owned(),
                self.computers.window(),
            )
        } else {
            (
                format!("the {} tab is shown", state.tab().title()),
                &self.window,
            )
        };
        if self.said.borrow().as_deref() != Some(said.as_str()) {
            crate::widgets::say_when_drawn(drawn_in, said.clone());
            self.said.replace(Some(said));
        }
    }

    /// Shows the outputs in the picture, each with its wallpaper.
    fn show_picture(&self, state: &Outputs<VahtLink>) {
        let mut thumbnails = self.thumbnails.borrow_mut();
        let faces = state
            .faces()
            .into_iter()
            .map(|face| Drawn {
                texture: thumbnails.get(&face.choice, face.pixels, state.directory()),
                frame: state.frame_around(&face.connector).cloned(),
                face,
            })
            .collect();
        self.picture.show(state.model().arrangement(), faces);
    }
}

/// Changes `window`'s state through `edit`, if it is still open, and shows
/// the change.
pub(super) fn changed(window: &Weak<OutputsWindow>, edit: impl FnOnce(&mut Outputs<VahtLink>)) {
    if let Some(window) = window.upgrade() {
        window.change(edit);
    }
}
