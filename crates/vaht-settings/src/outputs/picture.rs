//! The picture of the outputs, as GTK draws it.
//!
//! Each output's wallpaper is painted to scale where [`canvas`](super::canvas)
//! places it, in a window's frame of the style the output uses, with its name
//! on a plate. The plate and the marks take nothing from the style, so an output
//! is known whatever that looks like. Over each is a tile of its own, which
//! takes the focus and a screen reader's attention, and is outlined if its face
//! says so. A press selects an output, and a drag moves one that
//! is on.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk, glib, graphene, gsk, pango};
use vaht_settings_model::outputs::{ArrangedOutput, Arrangement};

use super::canvas::{Area, DRAG_THRESHOLD, Drag, View};
use super::state::{Face, FramePicture, FramePlace};

/// How tall the picture is at least, in pixels.
const HEIGHT_PIXELS: i32 = 260;

/// How large the picture makes itself at most for the frames in it to have
/// everything, in pixels across and down.
///
/// The window is no narrower than the picture, and the tabs need room below
/// it. Past this, frames leave out what has no room.
const LARGEST_PIXELS: [i32; 2] = [1200, 480];

/// How round the corners of an output are, in pixels.
const CORNER_RADIUS: f32 = 4.0;

/// How dark the plate under an output's name is, as the alpha of black.
const PLATE_SHADE: f32 = 0.63;

/// How strong the gray of an output whose wallpaper is not known is.
const UNKNOWN_FACE: f32 = 0.4;

/// How strong the text of an output that is off is.
const OFF_TEXT: f32 = 0.6;

/// The size of an output's connector written on it, in pixels.
const NAME_SIZE: f64 = 15.0;

/// The size of the lines below it (its model, whether it is primary or off),
/// in pixels.
const DETAIL_SIZE: f64 = 12.0;

/// The smallest text is made to fit an output, in pixels.
///
/// Lines that would need smaller are left out, the last first.
const SMALLEST_SIZE: f64 = 8.0;

/// The room kept between an output's lines and its edges, in pixels.
const LABEL_PADDING: f64 = 4.0;

/// The size of the "own" tag's text, in pixels.
const OWN_TAG_TEXT_SIZE: f64 = 11.0;

/// The room around the "own" tag's text, across and down, in pixels.
const OWN_TAG_PADDING: [f64; 2] = [5.0, 1.0];

/// How far the "own" tag sits in from its output's edges, in pixels.
const OWN_TAG_INSET: f64 = 4.0;

/// What the person did to the picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Gesture {
    /// Selected this output.
    Select(String),
    /// Dragged an output, which makes the outputs this.
    Arrange(Arrangement),
}

/// What is told of what the person does to the picture.
type Told = Box<dyn Fn(Gesture)>;

/// An output's face, with its wallpaper painted small and the frame around it,
/// each if it is ready.
#[derive(Debug, Clone)]
pub(super) struct Drawn {
    /// How it is painted.
    pub(super) face: Face,
    /// Its wallpaper painted small.
    pub(super) texture: Option<gdk::Texture>,
    /// The window's frame drawn around it.
    pub(super) frame: Option<FramePicture>,
}

/// What is told that the picture has another size.
type Resized = Box<dyn Fn()>;

/// The tile over one output.
#[derive(Debug)]
struct Tile {
    /// Its output, by connector.
    connector: String,
    /// It.
    widget: gtk::DrawingArea,
}

/// A press on an output, not yet a drag.
#[derive(Debug, Clone)]
struct Pressed {
    /// The output, by connector.
    connector: String,
    /// Whether it is on, and so can be dragged.
    is_on: bool,
}

/// The object behind [`OutputPicture`]: what it holds, and how GTK sizes
/// and draws it.
mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::{Arrangement, Cell, Drag, Drawn, Pressed, RefCell, Resized, Tile, Told, View};

    /// What the picture holds.
    #[derive(Default)]
    pub(in crate::outputs) struct OutputPicture {
        /// The outputs as arranged.
        pub(super) arrangement: RefCell<Arrangement>,
        /// How each is painted.
        pub(super) faces: RefCell<Vec<Drawn>>,
        /// The tiles over them.
        pub(super) tiles: RefCell<Vec<Tile>>,
        /// The output pressed, until the press ends.
        pub(super) pressed: RefCell<Option<Pressed>>,
        /// The drag going on, if one is.
        pub(super) drag: RefCell<Option<Drag>>,
        /// How the layout is drawn, as last allocated.
        pub(super) view: Cell<Option<View>>,
        /// What is told of what the person does.
        pub(super) gestured: RefCell<Option<Told>>,
        /// What is told that it has another size.
        pub(super) resized: RefCell<Option<Resized>>,
        /// The smallest it can be, in pixels across and down.
        pub(super) smallest: Cell<[i32; 2]>,
        /// The size last told of, or the one expected before it is laid out.
        pub(super) size: Cell<[i32; 2]>,
    }

    impl std::fmt::Debug for OutputPicture {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("OutputPicture")
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OutputPicture {
        const NAME: &'static str = "VahtOutputPicture";
        type Type = super::OutputPicture;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("outputpicture");
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for OutputPicture {
        fn dispose(&self) {
            for tile in self.tiles.borrow_mut().drain(..) {
                tile.widget.unparent();
            }
        }
    }

    impl WidgetImpl for OutputPicture {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let [width, height] = self.smallest.get();
            let side = if orientation == gtk::Orientation::Vertical {
                height
            } else {
                width
            };
            (side, side, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            self.obj()
                .allocate_tiles([f64::from(width), f64::from(height)]);
            if self.size.replace([width, height]) != [width, height] {
                self.obj().tell_resized();
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let picture = self.obj();
            picture.paint(snapshot);
            for tile in self.tiles.borrow().iter() {
                picture.snapshot_child(&tile.widget, snapshot);
            }
        }
    }
}

glib::wrapper! {
    /// The picture of the outputs.
    pub(in crate::outputs) struct OutputPicture(ObjectSubclass<imp::OutputPicture>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl OutputPicture {
    /// Returns an empty picture, which tells `gestured` what the person does
    /// to it.
    ///
    /// It takes itself to be `width` across until it is laid out.
    pub(super) fn new(width: i32, gestured: impl Fn(Gesture) + 'static) -> Self {
        let picture: Self = glib::Object::new();
        picture.imp().size.set([width, HEIGHT_PIXELS]);
        picture.imp().smallest.set([0, HEIGHT_PIXELS]);
        picture.set_hexpand(true);
        picture.imp().gestured.replace(Some(Box::new(gestured)));
        picture.follow_presses();
        picture
    }

    /// Shows `arrangement`, each output with its face in `faces`.
    pub(super) fn show(&self, arrangement: &Arrangement, faces: Vec<Drawn>) {
        let imp = self.imp();
        let connectors: Vec<&str> = arrangement
            .outputs()
            .iter()
            .map(ArrangedOutput::connector)
            .collect();
        let is_same = imp
            .tiles
            .borrow()
            .iter()
            .map(|tile| tile.connector.as_str())
            .eq(connectors.iter().copied());
        if !is_same {
            self.make_tiles(&connectors);
        }
        for tile in imp.tiles.borrow().iter() {
            let output = arrangement.output(&tile.connector);
            let face = faces
                .iter()
                .find(|drawn| drawn.face.connector == tile.connector);
            let marks = [
                ("outlined", face.is_some_and(|drawn| drawn.face.is_outlined)),
                ("missing", face.is_some_and(|drawn| drawn.face.is_missing)),
                ("framed", face.is_some_and(|drawn| drawn.frame.is_some())),
                ("off", output.is_some_and(|output| !output.setup.is_enabled)),
            ];
            for (mark, is_marked) in marks {
                if is_marked {
                    tile.widget.add_css_class(mark);
                } else {
                    tile.widget.remove_css_class(mark);
                }
            }
        }
        imp.arrangement.replace(arrangement.clone());
        imp.faces.replace(faces);
        self.queue_allocate();
        self.queue_draw();
    }

    /// Makes the picture large enough to draw each output of `arrangement` at
    /// least as large as `places` has it, within [`LARGEST_PIXELS`].
    ///
    /// It keeps its size while an output is dragged, so nothing moves under the
    /// pointer but that.
    pub(super) fn make_room(&self, arrangement: &Arrangement, places: &[FramePlace]) {
        let imp = self.imp();
        if imp.drag.borrow().is_some() {
            return;
        }
        let [width, height] = View::size_for(arrangement, places);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a size past the largest is cut to it"
        )]
        let [width, height] = [width, height].map(|side| side.ceil() as i32);
        let [widest, tallest] = LARGEST_PIXELS;
        let smallest = [width.min(widest), height.clamp(HEIGHT_PIXELS, tallest)];
        if imp.smallest.replace(smallest) == smallest {
            return;
        }
        if self.width() == 0 {
            // Not laid out yet: what it is expected to be.
            let [expected, _] = imp.size.get();
            imp.size.set([expected.max(smallest[0]), smallest[1]]);
        }
        self.queue_resize();
    }

    /// Gives the tile of the output on `connector` the focus.
    pub(super) fn focus_output(&self, connector: &str) {
        if let Some(tile) = self
            .imp()
            .tiles
            .borrow()
            .iter()
            .find(|tile| tile.connector == connector)
        {
            tile.widget.grab_focus();
        }
    }

    /// Makes a tile for each of `connectors`, in place of those there were.
    fn make_tiles(&self, connectors: &[&str]) {
        let mut tiles = self.imp().tiles.borrow_mut();
        for tile in tiles.drain(..) {
            tile.widget.unparent();
        }
        for connector in connectors {
            // Not a box: Tab passes those over for what is in them.
            let widget = gtk::DrawingArea::builder()
                .accessible_role(gtk::AccessibleRole::Button)
                .focusable(true)
                .css_classes(["output"])
                .build();
            widget.update_property(&[gtk::accessible::Property::Label(&format!(
                "Output {connector}"
            ))]);
            let keys = gtk::EventControllerKey::new();
            let weak = self.downgrade();
            let selected = (*connector).to_owned();
            keys.connect_key_pressed(move |_, key, _, _| {
                let is_press = matches!(
                    key,
                    gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space | gdk::Key::KP_Space
                );
                if is_press && let Some(picture) = weak.upgrade() {
                    picture.tell(Gesture::Select(selected.clone()));
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            widget.add_controller(keys);
            widget.set_parent(self);
            tiles.push(Tile {
                connector: (*connector).to_owned(),
                widget,
            });
        }
    }

    /// Tells what the person did.
    fn tell(&self, gesture: Gesture) {
        if let Some(gestured) = &*self.imp().gestured.borrow() {
            gestured(gesture);
        }
    }

    /// Has `resized` called when the picture has another size, or is shown
    /// with another number of pixels to one of the window's.
    pub(super) fn connect_resized(&self, resized: impl Fn() + 'static) {
        self.imp().resized.replace(Some(Box::new(resized)));
        self.connect_realize(|picture| {
            if let Some(surface) = picture.native().and_then(|native| native.surface()) {
                let weak = picture.downgrade();
                surface.connect_scale_notify(move |_| {
                    if let Some(picture) = weak.upgrade() {
                        picture.tell_resized();
                    }
                });
            }
        });
    }

    /// Tells that the picture has another size, once it is laid out: what is
    /// told may lay it out again.
    fn tell_resized(&self) {
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(picture) = weak.upgrade()
                && let Some(resized) = &*picture.imp().resized.borrow()
            {
                resized();
            }
        });
    }

    /// Returns how many pixels of the screen make one of the window's.
    pub(super) fn pixel_scale(&self) -> f64 {
        self.native()
            .and_then(|native| native.surface())
            .map_or(1.0, |surface| surface.scale())
    }

    /// Returns where a frame goes around each output of `arrangement` that is
    /// on, as the picture would draw them; none while it has no room.
    pub(super) fn frame_places(&self, arrangement: &Arrangement) -> Vec<FramePlace> {
        let size = self.imp().size.get();
        if size.contains(&0) {
            return Vec::new();
        }
        let view = self.view(arrangement, size.map(f64::from));
        arrangement
            .outputs()
            .iter()
            .filter(|output| output.setup.is_enabled)
            .map(|output| {
                let area = view.on_screen(View::layout_area(output, arrangement));
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the picture is a few hundred pixels across"
                )]
                let size = [area.width, area.height].map(|side| side.round().max(1.0) as u32);
                FramePlace {
                    connector: output.connector().to_owned(),
                    size,
                }
            })
            .collect()
    }

    /// Returns the view `arrangement` is drawn with at `size`: anchored while
    /// an output is dragged, else fitted.
    fn view(&self, arrangement: &Arrangement, size: [f64; 2]) -> View {
        let mut drag = self.imp().drag.borrow_mut();
        if drag.as_ref().is_some_and(|drag| !drag.is_of(arrangement)) {
            *drag = None;
        }
        drag.as_ref()
            .and_then(|drag| drag.view(arrangement))
            .unwrap_or_else(|| View::fitting(arrangement, size))
    }

    /// Lays the tiles over their outputs, the picture being `size`.
    fn allocate_tiles(&self, size: [f64; 2]) {
        let imp = self.imp();
        let arrangement = imp.arrangement.borrow();
        let view = self.view(&arrangement, size);
        imp.view.set(Some(view));
        for tile in imp.tiles.borrow().iter() {
            let Some(output) = arrangement.output(&tile.connector) else {
                continue;
            };
            let area = view.on_screen(View::layout_area(output, &arrangement));
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the picture is a few hundred pixels across"
            )]
            let [x, y, width, height] =
                [area.x, area.y, area.width, area.height].map(|side| side.round() as i32);
            tile.widget
                .size_allocate(&gtk::Allocation::new(x, y, width.max(1), height.max(1)), -1);
        }
    }

    /// Returns the output under `point`, and whether it is on.
    fn output_at(&self, point: [f64; 2]) -> Option<Pressed> {
        let imp = self.imp();
        let view = imp.view.get()?;
        let arrangement = imp.arrangement.borrow();
        arrangement
            .outputs()
            .iter()
            .rev()
            .find(|output| {
                view.on_screen(View::layout_area(output, &arrangement))
                    .contains(point)
            })
            .map(|output| Pressed {
                connector: output.connector().to_owned(),
                is_on: output.setup.is_enabled,
            })
    }

    /// Selects an output pressed, and drags one that is on.
    fn follow_presses(&self) {
        let presses = gtk::GestureDrag::new();
        let weak = self.downgrade();
        presses.connect_drag_begin(move |gesture, x, y| {
            let Some(picture) = weak.upgrade() else {
                return;
            };
            let Some(hit) = picture.output_at([x, y]) else {
                gesture.set_state(gtk::EventSequenceState::Denied);
                return;
            };
            picture.focus_output(&hit.connector);
            picture.imp().pressed.replace(Some(hit.clone()));
            picture.tell(Gesture::Select(hit.connector));
        });
        let weak = self.downgrade();
        presses.connect_drag_update(move |_, across, down| {
            if let Some(picture) = weak.upgrade() {
                picture.dragged([across, down]);
            }
        });
        let weak = self.downgrade();
        presses.connect_drag_end(move |_, _, _| {
            if let Some(picture) = weak.upgrade() {
                let imp = picture.imp();
                imp.pressed.replace(None);
                imp.drag.replace(None);
                picture.queue_allocate();
                picture.queue_draw();
                // The outputs may need more or less room where they are now.
                picture.tell_resized();
            }
        });
        self.add_controller(presses);
    }

    /// The pointer pressed on an output moved `moved` from where it was
    /// pressed: past a few pixels, an output that is on is dragged.
    fn dragged(&self, moved: [f64; 2]) {
        let imp = self.imp();
        let Some(pressed) = imp.pressed.borrow().clone().filter(|pressed| pressed.is_on) else {
            return;
        };
        if imp.drag.borrow().is_none() {
            if moved[0].hypot(moved[1]) < DRAG_THRESHOLD {
                return;
            }
            let Some(view) = imp.view.get() else {
                return;
            };
            let begun = Drag::begin(&pressed.connector, &imp.arrangement.borrow(), view);
            imp.drag.replace(begun);
        }
        let arrangement = imp
            .drag
            .borrow()
            .as_ref()
            .map(|drag| drag.arrangement(moved));
        if let Some(arrangement) = arrangement {
            self.tell(Gesture::Arrange(arrangement));
        }
    }

    /// Paints each output's face, name and marks.
    fn paint(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let Some(view) = imp.view.get() else {
            return;
        };
        let arrangement = imp.arrangement.borrow();
        let faces = imp.faces.borrow();
        for output in arrangement.outputs() {
            let area = view.on_screen(View::layout_area(output, &arrangement));
            let drawn = faces
                .iter()
                .find(|drawn| drawn.face.connector == output.connector());
            // Where what is on it goes: inside its frame, if it has one.
            let mut inside = area;
            if output.setup.is_enabled {
                if let Some(frame) = drawn.and_then(|drawn| drawn.frame.as_ref()) {
                    let around = area.rounded();
                    inside = around.within(frame.content, frame.size);
                    paint_face(snapshot, inside, drawn, 0.0);
                    snapshot.append_texture(&frame.texture, &rect(around));
                } else {
                    paint_face(snapshot, area, drawn, CORNER_RADIUS);
                }
            }
            if drawn.is_some_and(|drawn| drawn.face.has_own) {
                self.mark_own(snapshot, inside);
            }
            self.write_lines(snapshot, inside, output);
        }
    }

    /// Returns a line of `text`, `size` pixels high.
    ///
    /// The line is not hinted: GTK's GPU renderer can draw a hinted glyph a
    /// row above the box it keeps of it, which takes the top row off
    /// flat-topped letters (upstream.md, issue 23).
    fn layout(&self, text: &str, size: f64) -> pango::Layout {
        let context = self.create_pango_context();
        match cairo::FontOptions::new() {
            Ok(mut options) => {
                options.set_hint_style(cairo::HintStyle::None);
                pangocairo::functions::context_set_font_options(&context, Some(&options));
            }
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the outputs' names are hinted, and may lose their top row"
            ),
        }
        let layout = pango::Layout::new(&context);
        layout.set_text(text);
        let mut font = self.pango_context().font_description().unwrap_or_default();
        font.set_absolute_size(size * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout
    }

    /// Marks `area`'s top right corner with an "own" tag: its output has a
    /// choice of its own. The tag is the picture's color, the accent.
    fn mark_own(&self, snapshot: &gtk::Snapshot, area: Area) {
        let layout = self.layout("own", OWN_TAG_TEXT_SIZE);
        let (width, height) = layout.pixel_size();
        let size = [
            f64::from(width) + 2.0 * OWN_TAG_PADDING[0],
            f64::from(height) + 2.0 * OWN_TAG_PADDING[1],
        ];
        let tag = Area {
            x: area.x + area.width - size[0] - OWN_TAG_INSET,
            y: area.y + OWN_TAG_INSET,
            width: size[0],
            height: size[1],
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the tag is a few pixels high"
        )]
        let radius = (tag.height / 2.0) as f32;
        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rect(tag), radius));
        snapshot.append_color(&self.color(), &rect(tag));
        snapshot.pop();
        write(
            snapshot,
            &layout,
            [tag.x + OWN_TAG_PADDING[0], tag.y + OWN_TAG_PADDING[1]],
            &gdk::RGBA::WHITE,
        );
    }

    /// Writes the lines of `output` in the middle of `area`, on a plate.
    ///
    /// As many as fit are written, made smaller when they need to be.
    fn write_lines(&self, snapshot: &gtk::Snapshot, area: Area, output: &ArrangedOutput) {
        let is_on = output.setup.is_enabled;
        // One not connected says so in place of its model.
        let state = if !is_on {
            "off"
        } else if output.setup.is_primary {
            "primary"
        } else {
            ""
        };
        let lines: Vec<(&str, f64)> = [
            (output.connector(), NAME_SIZE),
            (output.known_as(), DETAIL_SIZE),
            (state, DETAIL_SIZE),
        ]
        .into_iter()
        .filter(|(line, _)| !line.is_empty())
        .collect();
        let room = [
            area.width - 2.0 * LABEL_PADDING,
            area.height - 2.0 * LABEL_PADDING,
        ];
        let sizes = |shown: &[(&str, f64)], fit: f64| -> Vec<[f64; 2]> {
            shown
                .iter()
                .map(|&(line, size)| {
                    let (width, height) = self.layout(line, size * fit).pixel_size();
                    [f64::from(width), f64::from(height)]
                })
                .collect()
        };
        for count in (1..=lines.len()).rev() {
            let shown = &lines[..count];
            let natural = sizes(shown, 1.0);
            let width = natural.iter().map(|size| size[0]).fold(0.0, f64::max);
            let height: f64 = natural.iter().map(|size| size[1]).sum();
            let fit = (room[0] / width).min(room[1] / height).min(1.0);
            let smallest = shown.iter().map(|&(_, size)| size).fold(f64::MAX, f64::min);
            if fit * smallest < SMALLEST_SIZE && count > 1 {
                continue;
            }
            let middle = [area.x + area.width / 2.0, area.y + area.height / 2.0];
            let plate = Area {
                x: middle[0] - width * fit / 2.0 - LABEL_PADDING,
                y: middle[1] - height * fit / 2.0 - LABEL_PADDING,
                width: width * fit + 2.0 * LABEL_PADDING,
                height: height * fit + 2.0 * LABEL_PADDING,
            };
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rect(plate), 3.0));
            snapshot.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, PLATE_SHADE), &rect(plate));
            snapshot.pop();
            let ink = gdk::RGBA::new(1.0, 1.0, 1.0, if is_on { 1.0 } else { OFF_TEXT });
            let mut top = middle[1] - height * fit / 2.0;
            for &(line, size) in shown {
                let layout = self.layout(line, size * fit);
                let (width, height) = layout.pixel_size();
                write(
                    snapshot,
                    &layout,
                    [middle[0] - f64::from(width) / 2.0, top],
                    &ink,
                );
                top += f64::from(height);
            }
            return;
        }
    }
}

/// Returns `area` as GTK has a rectangle.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the picture is a few hundred pixels across"
)]
fn rect(area: Area) -> graphene::Rect {
    graphene::Rect::new(
        area.x as f32,
        area.y as f32,
        area.width as f32,
        area.height as f32,
    )
}

/// Writes `layout` at `at`, in `ink`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the picture is a few hundred pixels across"
)]
fn write(snapshot: &gtk::Snapshot, layout: &pango::Layout, at: [f64; 2], ink: &gdk::RGBA) {
    snapshot.save();
    snapshot.translate(&graphene::Point::new(at[0] as f32, at[1] as f32));
    snapshot.append_layout(layout, ink);
    snapshot.restore();
}

/// Paints the face of an output that is on over `area`, as `drawn` says, its
/// corners rounded by `radius`.
fn paint_face(snapshot: &gtk::Snapshot, area: Area, drawn: Option<&Drawn>, radius: f32) {
    let rect = rect(area);
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, radius));
    match drawn {
        Some(Drawn {
            texture: Some(texture),
            ..
        }) => snapshot.append_texture(texture, &rect),
        Some(Drawn { face, .. }) => {
            snapshot.append_color(&crate::widgets::rgba(face.stand_in), &rect);
        }
        None => snapshot.append_color(&gdk::RGBA::new(0.5, 0.5, 0.5, UNKNOWN_FACE), &rect),
    }
    snapshot.pop();
}
