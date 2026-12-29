//! Running nested: the outputs are shown in a window of a host compositor,
//! and input comes from it.
//!
//! The window holds one output as large as itself, or the ones requested,
//! laid out as vaht has them and scaled to fit ([`view`]). Each is drawn into
//! an image of its own ([`nested_output`]), and the window shows the images.

mod nested_output;
mod view;

use std::fmt;

use smithay::backend::allocator::Format;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::{
    Color32F, Frame as _, ImportDma as _, Renderer as _, Texture as _,
};
use smithay::backend::winit::{self as host_window, WinitEvent, WinitGraphicsBackend};
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::winit::dpi::PhysicalSize;
use smithay::reexports::winit::platform::wayland::WindowAttributesWayland;
use smithay::reexports::winit::window::WindowAttributes;
use smithay::utils::{Logical, Physical, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};

use self::nested_output::{NestedOutput, PreferredSize};
use self::view::WindowView;
use super::requested_outputs::NamedOutput;
use super::{Backend, BackendError, RenderError, RenderPass, RequestedOutputs};
use crate::Compositor;
use crate::config::WantedMode;
use crate::event_source::EventSource;
use crate::outputs::{OutputControl, Outputs};
use crate::presentation::PresentationTickets;
use crate::resources::ResourceLedger;
use crate::scene::{PictureSource, RenderCaches};

/// What a nested vaht is to be started with, so that the driver does not wait for
/// the host to show each frame, which winit does already.
///
/// Waiting twice, half of the frames are skipped (upstream.md, 26). The first is
/// NVIDIA's driver's, the second Mesa's. They are not for the programs vaht
/// starts.
pub const NESTED_SWAP_VARIABLES: [(&str, &str); 2] =
    [("__GL_SYNC_TO_VBLANK", "0"), ("vblank_mode", "0")];

/// A window in a host compositor that shows vaht's outputs.
pub(crate) struct WinitBackend {
    /// The host window and its renderer.
    graphics: WinitGraphicsBackend<GlesRenderer>,
    /// The outputs, on and off, in the order requested; at least one.
    nested_outputs: Vec<NestedOutput>,
    /// Where the outputs' globals are advertised.
    display: DisplayHandle,
    /// How the window last showed the outputs, by where each on was.
    last_shown: Option<(WindowView, Vec<Rectangle<i32, Logical>>)>,
    /// The textures of the surfaces captures draw.
    capture_textures: RenderCaches<GlesTexture>,
    /// Tells the frames drawn apart.
    tickets: PresentationTickets,
    /// The host window's events, registered for as long as the backend lives.
    _events: EventSource<Compositor>,
}

impl WinitBackend {
    /// What outputs without a name of their own are called, before a number.
    const NAME_PREFIX: &str = "NESTED";

    /// The window's application id, by which the host's rules know it.
    const APPLICATION_ID: &str = "vaht-nested";

    /// The window's title.
    const TITLE: &str = "vaht, nested";

    /// The window's size when no outputs are requested, which it is then the
    /// size of.
    const DEFAULT_SIZE: (i32, i32) = (1280, 800);

    /// What shows around the outputs and in the lines between them.
    const SURROUNDINGS_COLOR: Color32F = Color32F::BLACK;

    /// Opens a window in the host compositor, with the outputs `requested` or
    /// one of the window's size.
    ///
    /// # Errors
    ///
    /// Returns an error if the window cannot be opened or its events cannot
    /// be registered.
    pub(crate) fn new(
        handle: &LoopHandle<'static, Compositor>,
        display: &DisplayHandle,
        ledger: &ResourceLedger,
        requested: Option<&RequestedOutputs>,
    ) -> Result<Self, BackendError> {
        let requested = requested.map(|requested| requested.named(Self::NAME_PREFIX));
        // In a row, as the outputs are at first.
        let size = requested.as_ref().map_or_else(
            || Self::DEFAULT_SIZE.into(),
            |outputs| Self::size_in_a_row(outputs),
        );
        let attributes = WindowAttributes::default()
            .with_title(Self::TITLE)
            .with_surface_size(PhysicalSize::new(size.w, size.h))
            .with_platform_attributes(Box::new(
                WindowAttributesWayland::default().with_name(Self::APPLICATION_ID, ""),
            ));
        let (graphics, events) = host_window::init_from_attributes::<GlesRenderer>(attributes)
            .map_err(|error| BackendError::open_window(&error))?;
        // vaht draws its own, which a script can move.
        graphics.window().set_cursor_visible(false);
        let nested_outputs = if let Some(outputs) = requested {
            outputs
                .into_iter()
                .map(|named| {
                    let preferred = PreferredSize::Fixed(named.size);
                    NestedOutput::new(named, preferred, display)
                })
                .collect()
        } else {
            let named = NamedOutput {
                name: format!("{}-1", Self::NAME_PREFIX),
                size: graphics.window_size(),
            };
            vec![NestedOutput::new(named, PreferredSize::Window, display)]
        };
        let events = EventSource::insert(handle, ledger, events, |event, (), compositor| {
            match event {
                WinitEvent::Resized { size, .. } => {
                    if let Backend::Winit(backend) = &compositor.backend {
                        backend.resize(size);
                    }
                    compositor.schedule_render();
                }
                WinitEvent::Input(input) => {
                    let covered = match &compositor.backend {
                        Backend::Winit(backend) => backend.view().map(|view| view.covered()),
                        Backend::Headless(_) | Backend::Drm(_) => None,
                    };
                    compositor.handle_input_within(input, covered);
                }
                WinitEvent::Redraw => compositor.render(),
                WinitEvent::CloseRequested => compositor.stop(),
                // Keyboard focus moving to or from the host window changes
                // nothing inside vaht.
                WinitEvent::Focus(_) => {}
            }
        })
        .map_err(|error| BackendError::RegisterEvents(error.error))?;
        Ok(Self {
            graphics,
            nested_outputs,
            display: display.clone(),
            last_shown: None,
            capture_textures: RenderCaches::default(),
            tickets: PresentationTickets::default(),
            _events: events,
        })
    }

    /// Returns the size of `outputs` side by side.
    fn size_in_a_row(outputs: &[NamedOutput]) -> Size<i32, Physical> {
        let width = outputs.iter().map(|named| named.size.w).sum();
        let height = outputs.iter().map(|named| named.size.h).max();
        (width, height.unwrap_or_default()).into()
    }

    /// Returns the outputs, laid out side by side.
    ///
    /// # Panics
    ///
    /// Never: the backend has at least one output.
    pub(crate) fn outputs(&self) -> Outputs {
        let (first, rest) = self
            .nested_outputs
            .split_first()
            .expect("the nested backend has at least one output");
        Outputs::in_a_row(
            first.output.clone(),
            rest.iter().map(|nested| nested.output.clone()).collect(),
        )
    }

    /// Returns the outputs that are on.
    fn enabled_outputs(&self) -> impl Iterator<Item = &NestedOutput> {
        self.nested_outputs
            .iter()
            .filter(|nested| nested.is_enabled())
    }

    /// Returns where each output that is on is in the layout.
    fn areas(&self) -> Vec<Rectangle<i32, Logical>> {
        self.enabled_outputs()
            .map(|nested| Outputs::geometry(&nested.output))
            .collect()
    }

    /// Returns how the window shows the outputs now, if it can show any.
    fn view(&self) -> Option<WindowView> {
        WindowView::fitting(self.graphics.window_size(), &self.areas())
    }

    /// Asks the host for a redraw, which arrives as a [`WinitEvent::Redraw`].
    pub(crate) fn schedule_render(&self) {
        self.graphics.window().request_redraw();
    }

    /// Draws `source` on each output that is on, and shows them in the window
    /// if anything looks different.
    pub(crate) fn render(&mut self, source: &dyn PictureSource) -> RenderPass {
        let mut pass = RenderPass::none();
        let mut has_changed = false;
        for nested in &mut self.nested_outputs {
            if !nested.is_enabled() {
                continue;
            }
            pass.drawn.push(nested.output.clone());
            match nested.draw(self.graphics.renderer(), source, &mut self.tickets) {
                Ok(Some(frame)) => {
                    has_changed |= frame.has_changed;
                    pass.reports.push(frame.report);
                    pass.shown.push(frame.shown);
                }
                Ok(None) => {}
                Err(error) => pass.result = pass.result.and(Err(error)),
            }
        }
        if let Err(error) = self.show(has_changed) {
            pass.result = pass.result.and(Err(error));
        }
        pass
    }

    /// Has what `frame` draws go to the window.
    ///
    /// OpenGL ES may have it go nowhere, as its context was made before the
    /// window: the window is then black (upstream.md, 27).
    #[expect(unsafe_code, reason = "OpenGL ES calls are unsafe functions")]
    fn draw_into_the_window(frame: &mut GlesFrame<'_, '_>) -> Result<(), GlesError> {
        frame.with_context(|gl| {
            let targets = [ffi::BACK];
            // SAFETY: the frame's context is current, with the window as what is
            // drawn to. The pointer is to a local that outlives the call, of the
            // length given.
            unsafe { gl.DrawBuffers(1, targets.as_ptr()) };
        })
    }

    /// Shows the outputs' images in the window, if one changed or they show
    /// elsewhere than before.
    ///
    /// # Errors
    ///
    /// Returns an error if the window could not be drawn or shown.
    fn show(&mut self, has_changed: bool) -> Result<(), RenderError> {
        let Some(view) = self.view() else {
            return Ok(());
        };
        let areas = self.areas();
        let layout = Some((view, areas.clone()));
        if !has_changed && self.last_shown == layout {
            return Ok(());
        }
        let images: Vec<(GlesTexture, Rectangle<i32, Physical>)> = self
            .enabled_outputs()
            .zip(&areas)
            .filter_map(|(nested, area)| Some((nested.texture()?.clone(), view.shown(*area))))
            .collect();
        let seams = view.seams(&areas);
        let window = self.graphics.window_size();
        {
            let (renderer, mut framebuffer) = self.graphics.bind().map_err(RenderError::Bind)?;
            // OpenGL's framebuffer is upside down relative to the window.
            let mut frame = renderer
                .render(&mut framebuffer, window, Transform::Flipped180)
                .map_err(RenderError::DrawWindow)?;
            Self::draw_into_the_window(&mut frame).map_err(RenderError::DrawWindow)?;
            frame
                .clear(Self::SURROUNDINGS_COLOR, &[Rectangle::from_size(window)])
                .map_err(RenderError::DrawWindow)?;
            for (texture, shown) in &images {
                let whole = [Rectangle::from_size(shown.size)];
                let source = Rectangle::from_size(texture.size().to_f64());
                frame
                    .render_texture_from_to(
                        texture,
                        source,
                        *shown,
                        &whole,
                        &whole,
                        Transform::Normal,
                        1.0,
                        None,
                        &[],
                    )
                    .map_err(RenderError::DrawWindow)?;
            }
            for seam in seams {
                frame
                    .draw_solid(
                        seam,
                        &[Rectangle::from_size(seam.size)],
                        Self::SURROUNDINGS_COLOR,
                    )
                    .map_err(RenderError::DrawWindow)?;
            }
            // The swap below waits for the drawing as the host needs it.
            let _drawn = frame.finish().map_err(RenderError::DrawWindow)?;
        }
        self.graphics.submit(None).map_err(RenderError::Submit)?;
        self.last_shown = layout;
        Ok(())
    }

    /// Returns the GPU buffer formats the renderer can import.
    pub(crate) fn dmabuf_formats(&mut self) -> Vec<Format> {
        self.graphics
            .renderer()
            .dmabuf_formats()
            .into_iter()
            .collect()
    }

    /// Returns the `linux-dmabuf` feedback clients start from, if the driver
    /// tells which GPU draws the window.
    pub(crate) fn dmabuf_default_feedback(&mut self) -> Option<DmabufFeedback> {
        let renderer = self.graphics.renderer();
        let node = EGLDevice::device_for_display(renderer.egl_context().display())
            .and_then(|device| device.try_get_render_node())
            .inspect_err(|error| tracing::warn!(%error, "the driver does not name the GPU"))
            .ok()
            .flatten()?;
        DmabufFeedbackBuilder::new(node.dev_id(), renderer.dmabuf_formats())
            .build()
            .inspect_err(|error| tracing::warn!(%error, "no dmabuf feedback"))
            .ok()
    }

    /// Imports a client's GPU buffer; returns whether the renderer can use
    /// it.
    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self.graphics.renderer().import_dmabuf(dmabuf, None) {
            Ok(_) => true,
            Err(error) => {
                tracing::debug!(%error, "a client's GPU buffer could not be imported");
                false
            }
        }
    }

    /// Returns the renderer.
    pub(crate) fn renderer(&mut self) -> &mut GlesRenderer {
        self.graphics.renderer()
    }

    /// Returns the renderer and the textures of the surfaces captures draw.
    pub(crate) fn capture_target(&mut self) -> (&mut GlesRenderer, &mut RenderCaches<GlesTexture>) {
        (self.graphics.renderer(), &mut self.capture_textures)
    }

    /// Frees textures cached for client buffers that no longer exist.
    pub(crate) fn release_unused_textures(&mut self) {
        for nested in &mut self.nested_outputs {
            nested.release_unused_textures();
        }
        self.capture_textures.drop_dead();
        if let Err(error) = self.graphics.renderer().cleanup_texture_cache() {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not free unused textures"
            );
        }
    }

    /// Matches an output that follows the host window to its new size.
    fn resize(&self, size: Size<i32, Physical>) {
        for nested in &self.nested_outputs {
            nested.window_resized(size);
        }
    }

    /// Returns the nested output state of `output`.
    fn nested_output_mut(&mut self, output: &Output) -> Option<&mut NestedOutput> {
        self.nested_outputs
            .iter_mut()
            .find(|nested| nested.output == *output)
    }
}

impl OutputControl for WinitBackend {
    fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
        let display = self.display.clone();
        if let Some(nested) = self.nested_output_mut(output) {
            nested.set_enabled(is_enabled, &display);
        }
    }

    fn set_transform(&mut self, output: &Output, transform: Transform) {
        output.change_current_state(None, Some(transform), None, None);
    }

    fn set_mode(&mut self, output: &Output, mode: Option<WantedMode>) {
        let window = self.graphics.window_size();
        let size = mode.map(|mode| Size::from((mode.width, mode.height)));
        if let Some(nested) = self.nested_output_mut(output) {
            nested.set_size(size, window);
        }
    }
}

impl fmt::Debug for WinitBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self
            .nested_outputs
            .iter()
            .map(|nested| nested.output.name())
            .collect();
        formatter
            .debug_struct("WinitBackend")
            .field("nested_outputs", &names)
            .finish_non_exhaustive()
    }
}
