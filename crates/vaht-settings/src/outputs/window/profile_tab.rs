//! The Profile tab: what can be set of the selected profile.
//!
//! Its cycle, whether it applies itself, its audio sinks, and what it
//! carries of the style, the wallpapers and the interface settings.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use gtk::{gio, glib};
use vaht_audio::{PatternChoice, Sink, pattern, select};
use vaht_settings_model::outputs::summary::{Piece, SummaryLine};
use vaht_settings_model::outputs::{AutoApply, Outranking, Part};

use super::bottom_bar::SaveAsNew;
use super::scoped::PartWords;
use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, PatternFinds};
use crate::widgets::{self, column, labeled_by, row};

/// How vaht picks the profile that applies by itself, for a person.
const AUTO_APPLY_RULE: &str = "When outputs are connected or vaht starts, the profile whose ticked \
     outputs are all connected applies by itself; if several are, the one ticking the most, \
     and on a tie the one listed first.";

/// What an output the layout turns on says, which cannot be unticked.
const REQUIRED: &str = "The layout turns this output on, so the profile cannot apply without it.";

/// How wide and high a color's square is, in pixels.
const SWATCH_PIXELS: i32 = 12;

/// How light the gray outline of a color's square is, from 0 to 1: seen on
/// a dark color and a light one.
const SWATCH_OUTLINE: f64 = 0.5;

/// How wide the field a sink's pattern is typed in is, in characters.
const PATTERN_CHARACTERS: i32 = 40;

/// What a pattern's button does to the window's state.
type Done = Box<dyn Fn(&mut Outputs<VahtLink>)>;

/// The group of the action that adds a sink's pattern.
const AUDIO_ACTIONS: &str = "audio";

/// The Profile tab.
#[derive(Debug)]
pub(super) struct ProfileTab {
    /// What holds it.
    root: gtk::Box,
    /// What it says while no profile is in use.
    none: gtk::Box,
    /// Saves the outputs shown as a new profile.
    save_as_new: SaveAsNew,
    /// What it shows of a profile.
    some: gtk::Box,
    /// The profile's name.
    title: gtk::Label,
    /// Whether it is in the cycle.
    cycled: gtk::CheckButton,
    /// The outputs whose being connected applies it, each to tick.
    connections: gtk::FlowBox,
    /// Each output's box, by its name.
    connection_boxes: RefCell<Vec<(String, gtk::CheckButton)>>,
    /// Whether it would apply by itself now.
    auto_note: gtk::Label,
    /// Where the patterns go.
    patterns: gtk::Box,
    /// Each pattern's row.
    pattern_rows: RefCell<Vec<PatternRow>>,
    /// Adds a pattern.
    add_sink: gtk::MenuButton,
    /// The sinks the Add sink menu was made of.
    menu_sinks: RefCell<Option<Vec<Sink>>>,
    /// What the profile carries of each part.
    carried: [CarriedSection; 3],
    /// The window.
    window: Weak<OutputsWindow>,
}

/// One audio pattern's row.
#[derive(Debug)]
struct PatternRow {
    /// Where it is typed.
    field: gtk::Entry,
    /// Moves it up.
    up: gtk::Button,
    /// Moves it down.
    down: gtk::Button,
    /// Makes the sink it finds the one that sounds now.
    use_now: gtk::Button,
    /// What it finds.
    finds: gtk::Label,
}

/// What the profile carries of one part.
#[derive(Debug)]
struct CarriedSection {
    /// The part.
    part: Part,
    /// What it says while it carries none.
    not_carried: gtk::Box,
    /// What it shows of what it carries.
    carried: gtk::Box,
    /// Says it carries each at its default.
    each_default: gtk::Label,
    /// The lines of what it carries.
    lines: gtk::Box,
    /// What the lines were made of.
    shown: RefCell<Option<Vec<SummaryLine>>>,
}

impl ProfileTab {
    /// Returns the tab of `window`, whose menu's actions `gtk_window` holds.
    pub(super) fn new(window: &Weak<OutputsWindow>, gtk_window: &gtk::Window) -> Self {
        let root = column();
        let none = column();
        none.append(&widgets::label("No profile is in use."));
        none.append(&widgets::dim(
            "A profile remembers how the outputs are set up, and can carry the audio device, \
             style and wallpapers to use with them.",
        ));
        let save_as_new = SaveAsNew::new(window);
        save_as_new.widget().set_halign(gtk::Align::Start);
        none.append(save_as_new.widget());
        let some = column();
        let title = widgets::strong("");
        let cycled = gtk::CheckButton::with_label("Include in the profile cycle");
        let weak = Weak::clone(window);
        cycled.connect_toggled(move |cycled| {
            let is_cycled = cycled.is_active();
            changed(&weak, |state| {
                state.edit_fields(|fields| fields.is_cycled = is_cycled);
            });
        });
        let applies = widgets::label("Applies by itself when these are connected:");
        applies.set_tooltip_text(Some(AUTO_APPLY_RULE));
        let connections = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(u32::MAX)
            .build();
        let auto_note = widgets::dim("");
        some.append(&title);
        some.append(&cycled);
        some.append(&applies);
        some.append(&connections);
        some.append(&auto_note);
        some.append(&widgets::label("Audio, best first:"));
        some.append(&widgets::dim(
            "Each line is a regular expression, matched against the start of a device's name. \
             The first line that finds a device picks it.",
        ));
        let patterns = column();
        some.append(&patterns);
        let add_sink = gtk::MenuButton::builder()
            .label("Add sink")
            .halign(gtk::Align::Start)
            .build();
        some.append(&add_sink);
        let audio = gio::SimpleActionGroup::new();
        let add = gio::SimpleAction::new("add", Some(glib::VariantTy::STRING));
        let weak = Weak::clone(window);
        add.connect_activate(move |_, pattern| {
            if let Some(pattern) = pattern.and_then(glib::Variant::str) {
                changed(&weak, |state| state.add_pattern(pattern));
            }
        });
        audio.add_action(&add);
        gtk_window.insert_action_group(AUDIO_ACTIONS, Some(&audio));
        let carried = [Part::Style, Part::Wallpaper, Part::Interface]
            .map(|part| CarriedSection::new(window, part));
        for section in &carried {
            some.append(&section.widget());
        }
        root.append(&none);
        root.append(&some);
        Self {
            root,
            none,
            save_as_new,
            some,
            title,
            cycled,
            connections,
            connection_boxes: RefCell::default(),
            auto_note,
            patterns,
            pattern_rows: RefCell::default(),
            add_sink,
            menu_sinks: RefCell::default(),
            carried,
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let profile = state.model().selected_profile();
        self.none.set_visible(profile.is_none());
        self.some.set_visible(profile.is_some());
        let Some(profile) = profile else {
            self.save_as_new.show(state);
            return;
        };
        self.title
            .set_label(&format!("Profile \"{}\"", profile.name));
        let fields = state.model().fields();
        if self.cycled.is_active() != fields.is_cycled {
            self.cycled.set_active(fields.is_cycled);
        }
        self.show_connections(state);
        self.show_patterns(state, &fields.audio);
        self.show_menu(state.sinks());
        for section in &self.carried {
            section.show(state);
        }
    }

    /// Shows the outputs whose being connected applies the profile, and
    /// whether it would apply now.
    fn show_connections(&self, state: &Outputs<VahtLink>) {
        let choices = state.model().connection_choices();
        let is_same = self
            .connection_boxes
            .borrow()
            .iter()
            .map(|(name, _)| name)
            .eq(choices.iter());
        if !is_same {
            while let Some(child) = self.connections.first_child() {
                self.connections.remove(&child);
            }
            let boxes = choices
                .iter()
                .map(|name| {
                    let check = gtk::CheckButton::with_label(name);
                    let weak = Weak::clone(&self.window);
                    let output = name.clone();
                    check.connect_toggled(move |check| {
                        let is_listed = check.is_active();
                        changed(&weak, |state| state.set_connection(&output, is_listed));
                    });
                    self.connections.append(&check);
                    (name.clone(), check)
                })
                .collect();
            self.connection_boxes.replace(boxes);
        }
        for (name, check) in &*self.connection_boxes.borrow() {
            let (is_listed, is_required) = state.connection(name);
            if check.is_active() != is_listed {
                check.set_active(is_listed);
            }
            check.set_sensitive(!is_required);
            check.set_tooltip_text(Some(if is_required {
                REQUIRED
            } else {
                AUTO_APPLY_RULE
            }));
        }
        let note = match state.model().auto_apply() {
            None | Some(AutoApply::WhenAsked) => {
                "With none ticked, it is applied only when chosen.".to_owned()
            }
            Some(AutoApply::NotConnected) => "Not every output ticked is connected now.".to_owned(),
            Some(AutoApply::Applies) => {
                "With the outputs connected now, it applies by itself.".to_owned()
            }
            Some(AutoApply::Outranked { by, reason }) => {
                let why = match reason {
                    Outranking::ListsMore => "it lists more outputs",
                    Outranking::WrittenFirst => "it lists as many and comes first",
                };
                format!(
                    "With the outputs connected now, \"{by}\" applies by itself instead: {why}."
                )
            }
        };
        widgets::show_words(&self.auto_note, Some(&note));
    }

    /// Shows the audio patterns `audio`, and what each finds.
    fn show_patterns(&self, state: &Outputs<VahtLink>, audio: &[String]) {
        if self.pattern_rows.borrow().len() != audio.len() {
            let mut rows = Vec::new();
            widgets::rebuild(&self.patterns, |holder| {
                rows = (0..audio.len())
                    .map(|at| PatternRow::new(&self.window, holder, at))
                    .collect();
            });
            self.pattern_rows.replace(rows);
        }
        for (at, (pattern_row, pattern)) in self.pattern_rows.borrow().iter().zip(audio).enumerate()
        {
            pattern_row.show(
                pattern,
                at + 1 < audio.len(),
                &PatternFinds::of(pattern, state.sinks()),
            );
        }
    }

    /// Makes the Add sink menu anew if the sinks there are changed.
    fn show_menu(&self, sinks: &[Sink]) {
        if self.menu_sinks.borrow().as_deref() == Some(sinks) {
            return;
        }
        let menu = gio::Menu::new();
        let general = gio::Menu::new();
        for choice in pattern::general_choices() {
            general.append_item(&choice_item(sinks, &choice));
        }
        menu.append_section(None, &general);
        let connected = gio::Menu::new();
        if sinks.is_empty() {
            // An item of no action, which is shown as one that cannot be
            // chosen.
            connected.append(Some("none were found"), Some("audio.none"));
        }
        for sink in sinks {
            let choices = gio::Menu::new();
            for choice in sink.pattern_choices() {
                choices.append_item(&choice_item(sinks, &choice));
            }
            connected.append_submenu(Some(&sink.description), &choices);
        }
        menu.append_section(Some("Connected now"), &connected);
        let typed = gio::Menu::new();
        let item = gio::MenuItem::new(Some("Type a pattern"), None);
        item.set_action_and_target_value(
            Some(&format!("{AUDIO_ACTIONS}.add")),
            Some(&String::new().to_variant()),
        );
        typed.append_item(&item);
        menu.append_section(None, &typed);
        self.add_sink.set_menu_model(Some(&menu));
        self.menu_sinks.replace(Some(sinks.to_vec()));
    }
}

/// Returns the menu item that adds `choice`, saying how many of `sinks` it
/// finds.
fn choice_item(sinks: &[Sink], choice: &PatternChoice) -> gio::MenuItem {
    let found = select::matching(sinks, &choice.pattern).map_or(0, |found| found.len());
    let item = gio::MenuItem::new(
        Some(&format!("{} ({found} connected now)", choice.label)),
        None,
    );
    item.set_action_and_target_value(
        Some(&format!("{AUDIO_ACTIONS}.add")),
        Some(&choice.pattern.to_variant()),
    );
    item
}

impl PatternRow {
    /// Returns the row of the pattern at `at`, in `window`, put in `holder`.
    fn new(window: &Weak<OutputsWindow>, holder: &gtk::Box, at: usize) -> Self {
        let line = row();
        let number = widgets::label(&format!("{}.", at + 1));
        let field = widgets::entry("", PATTERN_CHARACTERS);
        labeled_by(&field, &number);
        widgets::name(&field, &format!("audio-pattern-{at}"));
        let weak = Weak::clone(window);
        field.connect_changed(move |field| {
            let typed = field.text().to_string();
            changed(&weak, |state| state.type_pattern(at, &typed));
        });
        let button = |words: &str, done: Done| {
            let button = gtk::Button::with_label(words);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| changed(&weak, |state| done(state)));
            line.append(&button);
            button
        };
        line.append(&number);
        line.append(&field);
        let up = button(
            "Up",
            Box::new(move |state| {
                if let Some(above) = at.checked_sub(1) {
                    state.move_pattern_down(above);
                }
            }),
        );
        let down = button("Down", Box::new(move |state| state.move_pattern_down(at)));
        up.set_sensitive(at > 0);
        button("Remove", Box::new(move |state| state.remove_pattern(at)));
        let use_now = button(
            "Use now",
            Box::new(move |state| {
                let pattern = state.model().fields().audio.get(at).cloned();
                if let Some(name) =
                    pattern.and_then(|pattern| PatternFinds::of(&pattern, state.sinks()).picked)
                {
                    state.use_sink(&name);
                }
            }),
        );
        let finds = widgets::dim("");
        finds.set_margin_start(widgets::INDENT_PIXELS);
        holder.append(&line);
        holder.append(&finds);
        Self {
            field,
            up,
            down,
            use_now,
            finds,
        }
    }

    /// Shows `pattern`, which `found`; `has_next` says one is below it.
    fn show(&self, pattern: &str, has_next: bool, found: &PatternFinds) {
        widgets::show_text(&self.field, pattern);
        self.down.set_sensitive(has_next);
        self.use_now.set_sensitive(found.picked.is_some());
        self.finds.set_label(&found.says);
        if found.is_one {
            self.finds.remove_css_class("error");
            self.finds.add_css_class("dim-label");
        } else {
            self.finds.remove_css_class("dim-label");
            self.finds.add_css_class("error");
        }
        // Up is offered by place alone.
        let _ = &self.up;
    }
}

impl CarriedSection {
    /// Returns the section of `part`, in `window`.
    fn new(window: &Weak<OutputsWindow>, part: Part) -> Self {
        let words = PartWords::of(part);
        let not_carried = column();
        not_carried.append(&widgets::dim(&format!("Not carried: {}.", words.without)));
        let carry = gtk::Button::builder()
            .label(format!("Carry the {} shown", words.plural))
            .tooltip_text(format!(
                "Gives the profile the {} shown, to change on the {} tab",
                words.plural, words.tab
            ))
            .halign(gtk::Align::Start)
            .build();
        let weak = Weak::clone(window);
        carry.connect_clicked(move |_| changed(&weak, |state| state.set_carried(part, true)));
        not_carried.append(&carry);
        let carried = column();
        let each_default = widgets::label("Carried: each at its default.");
        let lines = column();
        let remove = gtk::Button::builder()
            .label(format!("Remove {}", words.single))
            .tooltip_text(format!("Then {}", words.without))
            .halign(gtk::Align::Start)
            .build();
        let weak = Weak::clone(window);
        remove.connect_clicked(move |_| changed(&weak, |state| state.set_carried(part, false)));
        carried.append(&each_default);
        carried.append(&lines);
        carried.append(&widgets::dim(&format!(
            "Changes on the {} tab go into the profile.",
            words.tab
        )));
        carried.append(&remove);
        Self {
            part,
            not_carried,
            carried,
            each_default,
            lines,
            shown: RefCell::default(),
        }
    }

    /// Returns what holds it, its heading first, to place in a window.
    fn widget(&self) -> gtk::Box {
        let section = column();
        section.set_margin_top(widgets::INDENT_PIXELS);
        section.append(&widgets::strong(PartWords::of(self.part).tab));
        section.append(&self.not_carried);
        section.append(&self.carried);
        section
    }

    /// Shows what the selected profile in `state` carries of the part.
    fn show(&self, state: &Outputs<VahtLink>) {
        let lines = state.carried(self.part);
        self.not_carried.set_visible(lines.is_none());
        self.carried.set_visible(lines.is_some());
        let Some(lines) = lines else {
            return;
        };
        self.each_default.set_visible(lines.is_empty());
        if self.shown.borrow().as_ref() == Some(&lines) {
            return;
        }
        widgets::clear(&self.lines);
        for line in &lines {
            self.lines.append(&summary_line(line));
        }
        self.shown.replace(Some(lines));
    }
}

/// Returns `line`: its scope, then its words and colors.
fn summary_line(line: &SummaryLine) -> gtk::Box {
    let shown = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    shown.append(&widgets::label(&format!("{}: ", line.title)));
    for piece in &line.pieces {
        match piece {
            Piece::Text(text) => shown.append(&widgets::label(text)),
            Piece::Swatch(color) => {
                let color = *color;
                let swatch = gtk::DrawingArea::builder()
                    .content_width(SWATCH_PIXELS)
                    .content_height(SWATCH_PIXELS)
                    .valign(gtk::Align::Center)
                    .build();
                swatch.set_draw_func(move |_, cairo, width, height| {
                    let rgba = widgets::rgba(color);
                    cairo.set_source_rgba(
                        f64::from(rgba.red()),
                        f64::from(rgba.green()),
                        f64::from(rgba.blue()),
                        f64::from(rgba.alpha()),
                    );
                    cairo.rectangle(0.0, 0.0, f64::from(width), f64::from(height));
                    // Nothing more can be drawn if painting fails: the
                    // swatch stays empty.
                    let _ = cairo.fill_preserve();
                    cairo.set_source_rgba(SWATCH_OUTLINE, SWATCH_OUTLINE, SWATCH_OUTLINE, 1.0);
                    cairo.set_line_width(1.0);
                    let _ = cairo.stroke();
                });
                shown.append(&swatch);
                shown.append(&widgets::label(&format!(" {color}")));
            }
        }
    }
    shown
}
