//! What an output shows: the elements of one frame, topmost first.
//!
//! Composition is the single walk over what is visible: drawing uses its
//! elements, and hit-testing ([`Scene::target_at`]) walks the same layers
//! and windows in the same order, so what is clicked is always what is seen
//! (01 §9). From the top: the overlay and top layers, the windows in the
//! above-dock stacking layer, the taskbar, the other windows, then the
//! bottom and background layers, then the wallpaper. Each
//! window contributes its client surfaces, then, if it is pseudo-transparent,
//! the piece of wallpaper beneath them, then the frame vaht draws.
//!
//! An output's frame holds only the windows that reach it (their frames,
//! surfaces and popups) and its own layer surfaces, so the windows on other
//! outputs cost it nothing.
//!
//! The scene joins four sources: the window manager says which windows are
//! shown and where, the [`Toplevels`] draw and hit-test their surfaces,
//! [`FrameTextures`] draws their frames, and the [`Taskbar`] itself.

mod backdrop;
mod blur;
mod color_element;
mod corner_texture;
mod frame_textures;
mod framed_panel;
mod menu_texture;
mod outline;
mod panel_image;
mod panel_texture;
mod picture;
mod region_element;
mod render_caches;
mod shaped_element;
mod snap_overlay;
mod surface_element;

use std::sync::Arc;

use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::utils::RelocateRenderElement;
use smithay::backend::renderer::element::{
    RenderElementStates, default_primary_scanout_output_compare,
};
use smithay::backend::renderer::{ImportAll, ImportMem, Renderer};
use smithay::desktop::utils::{
    OutputPresentationFeedback, send_dmabuf_feedback_surface_tree,
    surface_presentation_feedback_flags_from_states, surface_primary_scanout_output,
    take_presentation_feedback_surface_tree, under_from_surface_tree,
    update_surface_primary_scanout_output, with_surfaces_surface_tree,
};
use smithay::desktop::{PopupManager, WindowSurfaceType, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};
use smithay::wayland::dmabuf::DmabufFeedback;
use smithay::wayland::shell::wlr_layer::Layer;
use smithay::xwayland::X11Surface;

pub(crate) use self::backdrop::{Backdrop, PaintedPreview};
pub(crate) use self::blur::{BlurElement, BlurRenderer};
pub(crate) use self::color_element::{ColorElement, ColorRenderer};
pub(crate) use self::corner_texture::CornerTextures;
pub(crate) use self::frame_textures::FrameTextures;
pub(crate) use self::framed_panel::FramedPanel;
pub(crate) use self::menu_texture::MenuTexture;
pub(crate) use self::outline::Outline;
pub(crate) use self::panel_image::{ImageBytes, PanelImage, PanelImages, PanelPlacement};
pub(crate) use self::panel_texture::PanelTexture;
pub(crate) use self::picture::{Picture, SceneItem};
pub(crate) use self::region_element::RegionElement;
pub(crate) use self::render_caches::RenderCaches;
pub(crate) use self::shaped_element::ShapedElement;
pub(crate) use self::snap_overlay::SnapOverlay;
pub(crate) use self::surface_element::{
    Realizer, SurfaceElement, SurfaceSnapshot, SurfaceTextures, TreeLook,
};
use crate::color::ImageDescription;
use crate::config::BlurSettings;
use crate::config_banner::ConfigBanner;
use crate::cursor::Cursor;
use crate::key_mode_popup::ModePopup;
use crate::layers::{ABOVE_FULLSCREEN, ABOVE_WINDOWS, BELOW_WINDOWS, LayerMaps};
use crate::menu::MenuStack;
use crate::outputs::Outputs;
use crate::session_lock::SessionLock;
use crate::taskbar::{Taskbar, TaskbarHit};
use crate::taskbars::Taskbars;
use crate::tooltip::Tooltip;
use crate::toplevels::{Toplevel, Toplevels};
use crate::window_manager::{Area, FramePart, Window, WindowId, WindowManager};
use crate::xwayland::{WindowShape, XwaylandServer};

/// What is drawn where nothing else is, the wallpaper included: a dark
/// gray, [`Backdrop`]'s own background.
pub(crate) const BACKGROUND_COLOR: [f32; 4] = [0.1, 0.1, 0.1, 1.0];

smithay::backend::renderer::element::render_elements! {
    /// One drawable part of a frame.
    pub(crate) SceneElement<R> where R: ImportAll + ImportMem + BlurRenderer;
    /// A client surface: a window, one of its subsurfaces, or a popup.
    Surface = SurfaceElement<R>,
    /// A panel vaht drew itself, such as a titlebar.
    Panel = TextureRenderElement<R::TextureId>,
    /// The pointer's picture, which may go on the cursor plane.
    Pointer = MemoryRenderBufferRenderElement<R>,
    /// A plain colored rectangle, such as a border line.
    Solid = SolidColorRenderElement,
    /// A client surface drawn only inside its window's shape (an X11
    /// window's X Shape).
    Shaped = ShapedElement<SurfaceElement<R>>,
    /// What is behind part of a surface, blurred, as its program asks.
    Blur = BlurElement,
    /// A region of a picture drawn elsewhere in the frame, such as the
    /// wallpaper under a pseudo-transparent window.
    Region = RegionElement<TextureRenderElement<R::TextureId>>,
}

/// A renderer that draws scenes: it imports client and vaht's own
/// buffers, and blurs.
pub(crate) trait SceneRenderer:
    Renderer + ImportAll + ImportMem + BlurRenderer + ColorRenderer
{
}

impl<R: Renderer + ImportAll + ImportMem + BlurRenderer + ColorRenderer> SceneRenderer for R {}

/// One drawable part of a frame, in that output's colors.
///
/// It is moved from global coordinates to where it is on one output.
pub(crate) type OutputElement<R> = ColorElement<RelocateRenderElement<SceneElement<R>>>;

/// Where renderers get what an output or a window shows, as owned data:
/// they never read the scene's surfaces themselves.
pub(crate) trait PictureSource {
    /// Returns what `output` shows, topmost first, relative to its top left
    /// corner, in `target`'s colors.
    fn output_picture(&self, output: &Output, target: ImageDescription) -> Picture;

    /// Returns what window `id` draws itself, at `scale`, as `part` says, in
    /// sRGB.
    ///
    /// The corner of what is shown is at the origin.
    fn window_picture(&self, id: WindowId, part: WindowPart, scale: Scale<f64>) -> Picture;
}

impl PictureSource for Scene<'_> {
    fn output_picture(&self, output: &Output, target: ImageDescription) -> Picture {
        self.output_picture_of(output, target)
    }

    fn window_picture(&self, id: WindowId, part: WindowPart, scale: Scale<f64>) -> Picture {
        self.window_picture_of(id, part, scale)
    }
}

/// How much of a window a capture of it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowPart {
    /// What the program draws, inside its window geometry: what a window
    /// shared with another program shows.
    Content,
    /// The content with vaht's frame around it (titlebar, borders, handle),
    /// as it looks on screen, nothing over or under it.
    Framed,
}

/// What of a window is under a point.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WindowTarget {
    /// One of the client's surfaces.
    Surface {
        /// The window it belongs to.
        window: WindowId,
        /// The client surface drawn.
        surface: WlSurface,
        /// The surface's origin, in global coordinates.
        origin: Point<f64, Logical>,
    },
    /// Part of the frame vaht draws around it.
    Frame {
        /// The window the frame surrounds.
        window: WindowId,
        /// Which part.
        part: FramePart,
    },
}

impl WindowTarget {
    /// Returns the window the target belongs to.
    pub(crate) const fn window(&self) -> WindowId {
        match self {
            Self::Surface { window, .. } | Self::Frame { window, .. } => *window,
        }
    }
}

/// What is under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PointerTarget {
    /// A window, or its frame.
    Window(WindowTarget),
    /// The taskbar: one of its widgets, or its background.
    Taskbar(Option<TaskbarHit>),
    /// A locker's surface, while the session is locked.
    Lock {
        /// The surface under the pointer.
        surface: WlSurface,
        /// That surface's origin, in global coordinates.
        origin: Point<f64, Logical>,
    },
    /// An X11 program's override-redirect window: its menu, tooltip or
    /// drop-down.
    Unmanaged {
        /// The surface under the pointer.
        surface: WlSurface,
        /// That surface's origin, in global coordinates.
        origin: Point<f64, Logical>,
    },
    /// A layer surface.
    Layer {
        /// The surface under the pointer (the layer surface, or one of its
        /// subsurfaces).
        surface: WlSurface,
        /// That surface's origin, in global coordinates.
        origin: Point<f64, Logical>,
        /// Whether its layer is below the windows: a wallpaper or a desktop
        /// widget, which counts as the desktop for bindings.
        is_below_windows: bool,
    },
}

impl PointerTarget {
    /// Returns the window under the pointer, if it is a window: the one a
    /// press focuses, and sloppy focus follows.
    pub(crate) const fn window(&self) -> Option<WindowId> {
        match self {
            Self::Window(target) => Some(target.window()),
            Self::Taskbar(_) | Self::Layer { .. } | Self::Unmanaged { .. } | Self::Lock { .. } => {
                None
            }
        }
    }

    /// Returns the window a binding run here acts on.
    ///
    /// It is the window under the pointer, or the one whose taskbar entry it
    /// is on.
    pub(crate) const fn binding_window(&self) -> Option<WindowId> {
        match self {
            Self::Taskbar(Some(hit)) => hit.window(),
            Self::Window(_)
            | Self::Taskbar(None)
            | Self::Layer { .. }
            | Self::Unmanaged { .. }
            | Self::Lock { .. } => self.window(),
        }
    }

    /// Returns the client surface under the pointer and its origin.
    ///
    /// It is none if the pointer is over a frame rather than a surface.
    pub(crate) fn client_surface(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        match self {
            Self::Window(WindowTarget::Surface {
                surface, origin, ..
            })
            | Self::Layer {
                surface, origin, ..
            }
            | Self::Unmanaged { surface, origin }
            | Self::Lock { surface, origin } => Some((surface.clone(), *origin)),
            Self::Window(WindowTarget::Frame { .. }) | Self::Taskbar(_) => None,
        }
    }
}

/// What the outputs show, in global coordinates.
///
/// That is their layer surfaces, and the windows shown, with their frames;
/// each output draws its part.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scene<'state> {
    /// Which windows are shown, and where.
    window_manager: &'state WindowManager,
    /// The windows' surfaces.
    toplevels: &'state Toplevels,
    /// What vaht draws itself.
    drawn: Drawn<'state>,
    /// The outputs' layer surfaces.
    layers: LayerMaps<'state>,
    /// The pointer and where it is, when vaht draws it.
    ///
    /// It is drawn on outputs no host draws it on, and in screenshots that ask
    /// for it.
    pointer: Option<(&'state Cursor, Point<f64, Logical>)>,
    /// A window the pointer passes through: one dragged along with a drag
    /// and drop, which is no drop target itself.
    passed_through: Option<WindowId>,
}

/// The `linux-dmabuf` feedback for a client surface on one output.
///
/// Every tranche is one the renderer can read, including the scanout-preferred
/// tranche, so this single feedback works whether vaht puts a surface straight
/// on a plane or composites it. Keeping it unchanged is essential: NVIDIA's
/// Vulkan WSI invalidates Wine's swapchain whenever the tranches change, which
/// recreates the Steam overlay renderer and respawns its helper every frame.
#[derive(Debug, Clone)]
pub(crate) struct SurfaceDmabufFeedback {
    /// Scanout-friendly formats first, followed by every renderable format.
    pub(crate) feedback: DmabufFeedback,
}

impl SurfaceDmabufFeedback {
    /// Returns the one of `known` that says the same, or this.
    ///
    /// Outputs that say the same then have one feedback between them. A surface
    /// is told of its output's at each frame, which costs nothing if it is the
    /// one it has, but a comparison of every format if it is another's equal.
    pub(crate) fn shared_with<'known>(
        self,
        known: impl IntoIterator<Item = &'known Arc<Self>>,
    ) -> Arc<Self> {
        known
            .into_iter()
            .find(|other| other.feedback == self.feedback)
            .map_or_else(|| Arc::new(self), Arc::clone)
    }
}

/// What vaht draws itself.
///
/// That is the windows' frames, the taskbar, the menus and a resize's outline
/// over the windows, and the wallpaper beneath them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Drawn<'state> {
    /// The windows' frames, as the renderer takes them.
    pub(crate) frames: &'state FrameTextures,
    /// The taskbars drawn, with their windows lists and trays as they were.
    pub(crate) taskbars: &'state Taskbars,
    /// The menus open.
    pub(crate) menus: &'state MenuStack,
    /// The wallpaper.
    pub(crate) backdrop: &'state Backdrop,
    /// The outline of an outline resize.
    pub(crate) outline: &'state Outline,
    /// The tooltip, if one shows.
    pub(crate) tooltip: &'state Tooltip,
    /// The panel showing a level just changed, if one shows.
    pub(crate) level_indicator: &'state Tooltip,
    /// The popup of the key mode on, if it shows.
    pub(crate) key_mode_popup: &'state ModePopup,
    /// The notice that the configuration has problems, if it has.
    pub(crate) config_banner: &'state ConfigBanner,
    /// X11 programs' override-redirect windows, when Xwayland runs.
    pub(crate) xwayland: Option<&'state XwaylandServer>,
    /// The session lock: while locked, the outputs show only it.
    pub(crate) lock: &'state SessionLock,
    /// How strongly what is behind surfaces asking for it is blurred; the
    /// window manager says whether, by output.
    pub(crate) blur: BlurSettings,
    /// Where a moved window would snap, and the layout picker.
    pub(crate) snap: &'state SnapOverlay,
}

impl<'state> Scene<'state> {
    /// Creates the scene of the windows `window_manager` shows, drawn from
    /// their `toplevels`.
    ///
    /// It has what vaht has `drawn` itself, between the outputs' `layers`.
    pub(crate) const fn new(
        window_manager: &'state WindowManager,
        toplevels: &'state Toplevels,
        drawn: Drawn<'state>,
        layers: LayerMaps<'state>,
    ) -> Self {
        Self {
            window_manager,
            toplevels,
            drawn,
            layers,
            pointer: None,
            passed_through: None,
        }
    }

    /// Returns the scene with the pointer passing through `window`, if
    /// given: it is found under no point.
    #[must_use]
    pub(crate) const fn passing_through(mut self, window: Option<WindowId>) -> Self {
        self.passed_through = window;
        self
    }

    /// Returns the scene with `cursor` drawn at `location` (global
    /// coordinates), over everything.
    #[must_use]
    pub(crate) const fn with_pointer(
        mut self,
        cursor: &'state Cursor,
        location: Point<f64, Logical>,
    ) -> Self {
        self.pointer = Some((cursor, location));
        self
    }

    /// Returns how client surfaces are taken at `scale`, as translucent as
    /// `alpha`.
    const fn look(scale: Scale<f64>, alpha: f32) -> TreeLook {
        TreeLook {
            scale,
            alpha,
            kind: Kind::Unspecified,
        }
    }

    /// Returns the windows shown, from top to bottom, with their toplevels.
    pub(crate) fn windows(
        &self,
    ) -> impl Iterator<Item = (&'state Window, &'state Toplevel)> + 'state {
        let toplevels = self.toplevels;
        self.window_manager
            .shown_top_down()
            .filter_map(move |window| Some((window, toplevels.get(window.id())?)))
    }

    /// Returns what is under `point` (global coordinates).
    ///
    /// A layer surface above the windows, the topmost shown window's client
    /// surface or frame, or a layer surface below the windows.
    pub(crate) fn target_at(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        if self.drawn.lock.is_locked() {
            return self.lock_target_at(point);
        }
        let layer = |layers, is_below_windows| {
            self.layers
                .surface_under(layers, point)
                .map(|(surface, origin)| PointerTarget::Layer {
                    surface,
                    origin,
                    is_below_windows,
                })
        };
        self.unmanaged_at(point)
            .or_else(|| layer(self.layers_above_windows_at(point), false))
            .or_else(|| self.window_at(point, true).map(PointerTarget::Window))
            .or_else(|| {
                self.shown_taskbars()
                    .find(|taskbar| taskbar.covers(point))
                    .map(|taskbar| PointerTarget::Taskbar(taskbar.hit_at(point)))
            })
            .or_else(|| self.window_at(point, false).map(PointerTarget::Window))
            .or_else(|| layer(&BELOW_WINDOWS, true))
    }

    /// Takes the presentation feedback of the client surfaces `output` shows
    /// best.
    ///
    /// It is taken after a frame was drawn on it with the elements `states`.
    ///
    /// The backend sends it when the frame shows. A surface on two outputs is
    /// told of the one showing most of it.
    pub(crate) fn presentation_feedback(
        &self,
        output: &Output,
        states: &RenderElementStates,
    ) -> OutputPresentationFeedback {
        let roots = self.client_surfaces(output);
        // The output lets go of a window that left it only when told of the
        // frame without it. Else the window stays its own: paced by it, and
        // told of no frame shown on the output it went to.
        let elsewhere = self.windows_elsewhere(output);
        for root in roots.iter().chain(&elsewhere) {
            with_surfaces_surface_tree(root, |surface, data| {
                update_surface_primary_scanout_output(
                    surface,
                    output,
                    data,
                    None,
                    states,
                    default_primary_scanout_output_compare,
                );
            });
        }
        let mut feedback = OutputPresentationFeedback::new(output);
        for root in &roots {
            take_presentation_feedback_surface_tree(
                root,
                &mut feedback,
                surface_primary_scanout_output,
                |surface, _| surface_presentation_feedback_flags_from_states(surface, None, states),
            );
        }
        feedback
    }

    /// Tells each client surface shown mostly on `output` which buffers suit
    /// it now (`linux-dmabuf` feedback). The feedback is deliberately the same
    /// for every surface and every frame, even when a framebuffer could not be
    /// scanned out: a fullscreen game keeps drawing scanout-friendly buffers,
    /// and vaht still composites any buffer whose format it can render.
    pub(crate) fn send_dmabuf_feedback(&self, output: &Output, feedback: &SurfaceDmabufFeedback) {
        for root in self.client_surfaces(output) {
            send_dmabuf_feedback_surface_tree(
                &root,
                output,
                surface_primary_scanout_output,
                |_, _| &feedback.feedback,
            );
        }
    }

    /// Returns the root surfaces of the clients `output` may show, each with
    /// its subsurfaces beneath it.
    ///
    /// They are the windows that reach it and X programs' menus, the output's layer
    /// surfaces, their popups, and while locked only the output's lock
    /// surface.
    fn client_surfaces(&self, output: &Output) -> Vec<WlSurface> {
        if self.drawn.lock.is_locked() {
            return self
                .drawn
                .lock
                .surface_on(output)
                .cloned()
                .into_iter()
                .collect();
        }
        let mut roots: Vec<WlSurface> = self
            .windows_reaching(Outputs::geometry(output))
            .filter_map(|(_, toplevel)| toplevel.wl_surface())
            .collect();
        roots.extend(
            self.drawn
                .xwayland
                .into_iter()
                .flat_map(XwaylandServer::unmanaged)
                .filter_map(X11Surface::wl_surface),
        );
        roots.extend(
            layer_map_for_output(output)
                .layers()
                .map(|layer| layer.wl_surface().clone()),
        );
        let popups: Vec<WlSurface> = roots
            .iter()
            .flat_map(PopupManager::popups_for_surface)
            .map(|(popup, _)| popup.wl_surface().clone())
            .collect();
        roots.extend(popups);
        roots
    }

    /// Returns the items to draw at `scale`, topmost first, as damage
    /// tracking expects.
    ///
    /// Only what reaches `area`, the output drawn, is in it.
    fn items(&self, scale: Scale<f64>, area: Area) -> Vec<SceneItem> {
        // The pointer is above everything; then the menus, above even the
        // overlay layer.
        let mut items = self
            .pointer
            .map(|(cursor, location)| cursor.render_elements(location, scale))
            .unwrap_or_default();
        items.extend(self.drawn.tooltip.render_elements(scale));
        items.extend(self.drawn.level_indicator.render_elements(scale));
        items.extend(self.drawn.key_mode_popup.render_elements(scale));
        items.extend(self.drawn.config_banner.render_elements(scale));
        items.extend(self.drawn.menus.render_elements(scale));
        items.extend(self.drawn.outline.render_elements(scale, 1.0));
        items.extend(self.drawn.snap.picker_element(scale));
        // An X program's menus and tooltips are over every window.
        for window in self
            .drawn
            .xwayland
            .into_iter()
            .flat_map(XwaylandServer::unmanaged)
        {
            // Its geometry is its own; where it is on screen is where X
            // last placed it.
            let origin = window.last_configure().loc.to_physical_precise_round(scale);
            let surfaces = Toplevel::x11_snapshots(window, origin, Self::look(scale, 1.0));
            let shape = self
                .drawn
                .xwayland
                .and_then(|server| server.shape_of(window));
            items.extend(Self::clipped(surfaces, shape, origin, scale));
        }
        let above = |whole| self.layers_above_windows(whole);
        self.push_layers(&mut items, above, scale, area);
        self.push_windows(&mut items, scale, true, area);
        items.extend(
            self.shown_taskbars()
                .filter_map(|taskbar| taskbar.item(scale)),
        );
        self.push_windows(&mut items, scale, false, area);
        self.push_layers(&mut items, |_| &BELOW_WINDOWS, scale, area);
        items.extend(self.drawn.backdrop.render_elements(scale));
        items
    }

    /// Returns what `output` shows, topmost first, at its scale and
    /// relative to its top left corner, in `target`'s colors.
    fn output_picture_of(&self, output: &Output, target: ImageDescription) -> Picture {
        let scale = output.current_scale().fractional_scale().into();
        let area = Outputs::geometry(output);
        let corner: Point<i32, Physical> = area.loc.to_physical_precise_round(scale);
        let toward_origin = Point::from((-corner.x, -corner.y));
        let items = if self.drawn.lock.is_locked() {
            self.lock_items(output, corner, scale)
        } else {
            self.items(scale, area)
        };
        let shown = Rectangle::new(corner, area.size.to_physical_precise_round(scale));
        let items = SceneItem::within(items, shown, scale);
        Self::picture(items, target, (toward_origin, scale))
    }

    /// Returns `items` moved by `offset` and drawn in `target`'s colors at
    /// `scale`.
    ///
    /// Each surface's is from what it said its pixels mean, everything else
    /// from sRGB.
    fn picture(
        items: Vec<SceneItem>,
        target: ImageDescription,
        (offset, scale): (Point<i32, Physical>, Scale<f64>),
    ) -> Picture {
        Picture {
            items,
            target,
            offset,
            scale,
        }
    }

    /// Returns what window `id` draws itself, at `scale`, with the corner of
    /// its content at the origin.
    ///
    /// It has no frame, nor anything over it, as a window shared to a stream
    /// shows. Nothing for a window not there.
    fn window_picture_of(&self, id: WindowId, part: WindowPart, scale: Scale<f64>) -> Picture {
        let (Some(window), Some(toplevel)) =
            (self.window_manager.window(id), self.toplevels.get(id))
        else {
            return Self::picture(
                Vec::new(),
                ImageDescription::SRGB,
                (Point::default(), scale),
            );
        };
        if part == WindowPart::Framed {
            return self.framed_window_picture(window, toplevel, scale);
        }
        let offset = window.surface_origin() - window.content_area().loc;
        let origin = offset.to_physical_precise_round(scale);
        // No clip to the window geometry is needed: the capture is the
        // content rectangle, which has the window's geometry at its origin,
        // so whatever lies outside the geometry is outside the capture.
        let (popups, own) = toplevel.surface_snapshots(origin, Self::look(scale, 1.0));
        let items = popups
            .into_iter()
            .chain(own)
            .map(SceneItem::Surface)
            .collect();
        // A shared window is shown in sRGB, as a stream's viewers see it.
        Self::picture(items, ImageDescription::SRGB, (Point::default(), scale))
    }

    /// Returns `window` as it looks on screen, its frame included, in sRGB.
    ///
    /// `toplevel` has its surfaces. Nothing else is drawn, and the frame's
    /// outer corner is at the origin.
    fn framed_window_picture(
        &self,
        window: &Window,
        toplevel: &Toplevel,
        scale: Scale<f64>,
    ) -> Picture {
        let origin = window.surface_origin().to_physical_precise_round(scale);
        // As on an output: the window's own surfaces only inside its shape,
        // popups wherever they are, the frame beneath.
        let (popups, own) = toplevel.surface_snapshots(origin, Self::look(scale, 1.0));
        let mut items: Vec<SceneItem> = popups.into_iter().map(SceneItem::Surface).collect();
        items.extend(Self::clipped(
            own,
            toplevel.geometry_shape().as_ref(),
            origin,
            scale,
        ));
        if window.has_frame() {
            items.extend(self.drawn.frames.render_elements(
                window.id(),
                &window.frame_geometry(),
                scale,
            ));
        }
        let corner: Point<i32, Physical> = window.outer_area().loc.to_physical_precise_round(scale);
        Self::picture(
            items,
            ImageDescription::SRGB,
            (Point::from((-corner.x, -corner.y)), scale),
        )
    }

    /// Returns what `output` (whose corner is at `corner`) shows while the
    /// session is locked.
    ///
    /// The pointer and the locker's surface; black until the locker gives one.
    fn lock_items(
        &self,
        output: &Output,
        corner: Point<i32, Physical>,
        scale: Scale<f64>,
    ) -> Vec<SceneItem> {
        let mut items = self
            .pointer
            .map(|(cursor, location)| cursor.render_elements(location, scale))
            .unwrap_or_default();
        if let Some(surface) = self.drawn.lock.surface_on(output) {
            items.extend(
                SurfaceSnapshot::tree(surface, corner, Self::look(scale, 1.0))
                    .into_iter()
                    .map(SceneItem::Surface),
            );
        }
        items
    }

    /// Appends the items of the windows shown, topmost first.
    ///
    /// With `is_above_dock` it is those in the above-dock layer, over the
    /// taskbar, else the rest.
    fn push_windows(
        &self,
        items: &mut Vec<SceneItem>,
        scale: Scale<f64>,
        is_above_dock: bool,
        area: Area,
    ) {
        let windows = self
            .windows()
            .filter(|(window, _)| self.window_manager.is_above_dock(window.id()) == is_above_dock);
        for (window, toplevel) in windows {
            // Where a moved window would snap is just under it, and may be
            // where the window is not.
            let snap = self.drawn.snap.preview_elements(window.id(), scale);
            if !Self::reaches(window, toplevel, area) {
                items.extend(snap);
                continue;
            }
            if window.shows_content() {
                let origin = window.surface_origin().to_physical_precise_round(scale);
                // Popups show wherever they are; the window's own surfaces
                // only inside its window geometry (and an X11 window's
                // shape): what a client draws outside it, a shadow or a part
                // of its interface laid out past the size it was given, is
                // not part of the window.
                let (popups, surfaces) = toplevel.surface_snapshots(
                    origin,
                    Self::look(scale, self.window_manager.opacity(window)),
                );
                items.extend(popups.into_iter().map(SceneItem::Surface));
                let shape = toplevel
                    .x11()
                    .zip(self.drawn.xwayland)
                    .and_then(|(surface, server)| server.shape_of(surface))
                    .cloned()
                    .or_else(|| toplevel.geometry_shape());
                items.extend(Self::clipped(surfaces, shape.as_ref(), origin, scale));
                items.extend(
                    toplevel
                        .wl_surface()
                        .filter(|_| window.is_blur_allowed())
                        .and_then(|surface| {
                            let blur = BlurSettings {
                                enabled: self.window_manager.blurs(window),
                                ..self.drawn.blur
                            };
                            BlurElement::beneath(&surface, origin, scale, blur)
                        })
                        .map(SceneItem::Blur),
                );
                items.extend(self.drawn.backdrop.piece_elements(window.id(), scale));
            }
            if window.has_frame() {
                let geometry = window.frame_geometry();
                items.extend(
                    self.drawn
                        .frames
                        .render_elements(window.id(), &geometry, scale),
                );
            }
            items.extend(snap);
        }
    }

    /// Returns the windows shown that reach `area`, from top to bottom,
    /// with their toplevels.
    fn windows_reaching(
        &self,
        area: Area,
    ) -> impl Iterator<Item = (&'state Window, &'state Toplevel)> + '_ {
        self.windows()
            .filter(move |(window, toplevel)| Self::reaches(window, toplevel, area))
    }

    /// Returns the root surfaces of the windows shown that do not reach
    /// `output`.
    fn windows_elsewhere(&self, output: &Output) -> Vec<WlSurface> {
        let area = Outputs::geometry(output);
        self.windows()
            .filter(|(window, toplevel)| !Self::reaches(window, toplevel, area))
            .filter_map(|(_, toplevel)| toplevel.wl_surface())
            .collect()
    }

    /// Returns whether `window` may draw in `area`, as [`Self::reach`] says.
    ///
    /// Where its frame is there, its popups are not gone through.
    fn reaches(window: &Window, toplevel: &Toplevel, area: Area) -> bool {
        window.outer_area().overlaps(area) || Self::reach(window, toplevel).overlaps(area)
    }

    /// Returns where `window`, whose surfaces `toplevel` has, may draw: its
    /// frame, and its surfaces and popups wherever they lie.
    pub(crate) fn reach(window: &Window, toplevel: &Toplevel) -> Area {
        let mut drawn = toplevel.drawn_extent();
        drawn.loc += window.surface_origin();
        window.outer_area().merge(drawn)
    }

    /// Returns `surfaces` as items, clipped to `shape` if the window is
    /// shaped.
    ///
    /// `shape` is relative to the window, whose corner is at `corner`.
    fn clipped(
        surfaces: Vec<SurfaceSnapshot>,
        shape: Option<&WindowShape>,
        corner: Point<i32, Physical>,
        scale: Scale<f64>,
    ) -> Vec<SceneItem> {
        let Some(shape) = shape else {
            return surfaces.into_iter().map(SceneItem::Surface).collect();
        };
        let clip = shape.clip(scale);
        surfaces
            .into_iter()
            .map(|surface| SceneItem::Shaped {
                id: shape.element_id(surface.id()),
                clip: clip.clone(),
                window_corner: corner,
                scale,
                surface,
            })
            .collect()
    }

    /// Returns whether the topmost window shown on the output covering `whole` is fullscreen.
    ///
    /// It then covers that output's top layer and taskbar, which neither show
    /// nor take clicks, and only the overlay layer is above it (01 §9). The
    /// other outputs are not covered.
    fn is_fullscreen_on_top_of(&self, whole: Rectangle<i32, Logical>) -> bool {
        self.window_manager
            .shown_top_down()
            .find(|window| window.outer_area().overlaps(whole))
            .is_some_and(|window| window.placement().is_fullscreen())
    }

    /// Returns the layers above the windows on the output covering `whole`.
    ///
    /// They are the overlay and top layers, or only the overlay above a
    /// fullscreen window.
    fn layers_above_windows(&self, whole: Rectangle<i32, Logical>) -> &'static [Layer] {
        if self.is_fullscreen_on_top_of(whole) {
            &ABOVE_FULLSCREEN
        } else {
            &ABOVE_WINDOWS
        }
    }

    /// Returns the layers above the windows on the output under `point`.
    fn layers_above_windows_at(&self, point: Point<f64, Logical>) -> &'static [Layer] {
        self.layers
            .area_at(point)
            .map_or(&ABOVE_WINDOWS, |whole| self.layers_above_windows(whole))
    }

    /// Returns the taskbars shown: none on an output a fullscreen window
    /// covers, nor those auto-hidden. A window on top of the fullscreen one
    /// on the same output uncovers the taskbar, wherever it is on the output.
    fn shown_taskbars(&self) -> impl Iterator<Item = &'state Taskbar> {
        self.drawn.taskbars.iter().filter(|taskbar| {
            let taskbar_area = taskbar.area();
            let output = self
                .layers
                .area_at(taskbar_area.loc.to_f64())
                .unwrap_or(taskbar_area);
            taskbar.is_shown() && !self.is_fullscreen_on_top_of(output)
        })
    }

    /// Returns the topmost shown window's client surface or frame at `point`.
    ///
    /// It is among those in the above-dock layer when `is_above_dock`, else
    /// among the rest.
    fn window_at(&self, point: Point<f64, Logical>, is_above_dock: bool) -> Option<WindowTarget> {
        let windows = self.windows().filter(|(window, _)| {
            self.window_manager.is_above_dock(window.id()) == is_above_dock
                && self.passed_through != Some(window.id())
        });
        windows.into_iter().find_map(|(window, toplevel)| {
            let id = window.id();
            let surface_origin = window.surface_origin();
            let shape = toplevel
                .x11()
                .zip(self.drawn.xwayland)
                .and_then(|(surface, server)| server.shape_of(surface));
            let is_in_shape =
                shape.is_none_or(|shape| shape.contains(point - surface_origin.to_f64()));
            if window.shows_content()
                && is_in_shape
                && let Some((surface, offset)) =
                    toplevel.surface_under(point - surface_origin.to_f64())
                // What is not shown takes no click either.
                && toplevel.shows_surface_at(&surface, point - surface_origin.to_f64())
            {
                // The pointer is given relative to where the client thinks
                // its window is (an X11 window lags while it moves).
                let origin = (offset + toplevel.pointer_origin(surface_origin)).to_f64();
                return Some(WindowTarget::Surface {
                    window: id,
                    surface,
                    origin,
                });
            }
            if !window.has_frame() {
                return None;
            }
            let part = window.frame_geometry().part_at(point)?;
            Some(WindowTarget::Frame { window: id, part })
        })
    }

    /// Returns the locker's surface under `point`, while locked: its
    /// output's.
    fn lock_target_at(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        let output = self.layers.outputs().at(point)?;
        let surface = self.drawn.lock.surface_on(output)?;
        let corner = Outputs::geometry(output).loc;
        let (surface, origin) = under_from_surface_tree(
            surface,
            point - corner.to_f64(),
            corner,
            WindowSurfaceType::ALL,
        )?;
        Some(PointerTarget::Lock {
            surface,
            origin: origin.to_f64(),
        })
    }

    /// Returns the override-redirect window under `point`, topmost first.
    fn unmanaged_at(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        self.drawn
            .xwayland
            .into_iter()
            .flat_map(XwaylandServer::unmanaged)
            .find_map(|window| {
                // The point is relative to the window; the origin comes
                // back in global coordinates.
                let corner = window.last_configure().loc;
                let shape = self
                    .drawn
                    .xwayland
                    .and_then(|server| server.shape_of(window));
                if shape.is_some_and(|shape| !shape.contains(point - corner.to_f64())) {
                    return None;
                }
                let (surface, origin) = window.surface_under(
                    point - corner.to_f64(),
                    corner,
                    WindowSurfaceType::ALL,
                )?;
                Some(PointerTarget::Unmanaged {
                    surface,
                    origin: origin.to_f64(),
                })
            })
    }

    /// Appends the items of the layer surfaces in the layers `layers_for`
    /// chooses, on the outputs over `area`.
    fn push_layers(
        &self,
        items: &mut Vec<SceneItem>,
        layers_for: impl Fn(Rectangle<i32, Logical>) -> &'static [Layer],
        scale: Scale<f64>,
        area: Area,
    ) {
        self.layers.each_over(area, layers_for, |surface, at| {
            let blur = BlurSettings {
                enabled: self.window_manager.blurs_at(at),
                ..self.drawn.blur
            };
            let origin = at.to_physical_precise_round(scale);
            items.extend(
                SurfaceSnapshot::layer(surface, origin, Self::look(scale, 1.0))
                    .into_iter()
                    .map(SceneItem::Surface),
            );
            items.extend(
                BlurElement::beneath(surface.wl_surface(), origin, scale, blur)
                    .map(SceneItem::Blur),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::{Format, Fourcc, Modifier};
    use smithay::wayland::dmabuf::DmabufFeedbackBuilder;

    use super::*;

    /// Returns the feedback of an output that takes `code`.
    fn feedback_of(code: Fourcc) -> SurfaceDmabufFeedback {
        let format = Format {
            code,
            modifier: Modifier::Linear,
        };
        SurfaceDmabufFeedback {
            feedback: DmabufFeedbackBuilder::new(0, [format])
                .build()
                .expect("the table of one format is written"),
        }
    }

    #[test]
    fn outputs_that_say_the_same_share_their_feedback() {
        let first = feedback_of(Fourcc::Argb8888).shared_with([]);
        let same = feedback_of(Fourcc::Argb8888).shared_with([&first]);
        let other = feedback_of(Fourcc::Xrgb8888).shared_with([&first]);
        assert!(Arc::ptr_eq(&first, &same), "one feedback for both");
        assert!(!Arc::ptr_eq(&first, &other), "it says something else");
    }
}
