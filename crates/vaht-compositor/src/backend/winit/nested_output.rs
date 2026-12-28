//! One output of a vaht nested in a host window.
//!
//! It is drawn into an image of its own ([`NestedOutput::draw`]), upright
//! whichever way it is turned, which the window then shows with the others'.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind as _, Offscreen as _};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Physical, Size, Transform};

use crate::Compositor;
use crate::backend::requested_outputs::NamedOutput;
use crate::backend::{FrameReport, RenderError};
use crate::presentation::{self, FrameCounter, FrameShown, PresentationTickets};
use crate::render::{OutputKey, OutputView, frame_input};
use crate::scene::{self, PictureSource, Realizer, RenderCaches};

/// What decides an output's size unless `outputs.toml` gives it a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreferredSize {
    /// The host window's own size, as it is resized.
    Window,
    /// This one, scaled to fit the window.
    Fixed(Size<i32, Physical>),
}

/// An output shown in the host window.
pub(super) struct NestedOutput {
    /// The output clients see.
    pub(super) output: Output,
    /// Its size without a mode of the configuration's.
    preferred: PreferredSize,
    /// Whether it is as large as the window now.
    follows_window: bool,
    /// Its global while it is on: clients see it, and it is drawn.
    global: Option<GlobalId>,
    /// What it was last drawn into.
    image: Option<OutputImage>,
    /// The textures of the surfaces it shows.
    textures: RenderCaches<GlesTexture>,
    /// The frames shown, which number their presentations.
    shown: FrameCounter,
}

/// The image an output is drawn into, which keeps what did not change.
struct OutputImage {
    /// The pixels.
    texture: GlesTexture,
    /// Knows what changed since the last frame, to draw only that.
    damage_tracker: OutputDamageTracker,
    /// The layout they are drawn in.
    view: OutputView,
}

/// What drawing an output did.
pub(super) struct NestedFrame {
    /// What clients are to be told of the frame.
    pub(super) report: FrameReport,
    /// When it showed.
    pub(super) shown: FrameShown,
    /// Whether anything on the output looks different.
    pub(super) has_changed: bool,
}

impl NestedOutput {
    /// The refresh rate reported. The host decides the real rate; clients only
    /// use this as a hint.
    const REFRESH_MILLIHERTZ: i32 = 60_000;

    /// The frames since an image that is drawn into every time was drawn into.
    const IMAGE_AGE: usize = 1;

    /// The age of an image that has nothing on it.
    const NEW_IMAGE_AGE: usize = 0;

    /// Creates the output `named`, as large as `preferred` says, and advertises
    /// it on `display`.
    pub(super) fn new(
        named: NamedOutput,
        preferred: PreferredSize,
        display: &DisplayHandle,
    ) -> Self {
        let output = Output::new(
            named.name,
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "vaht".to_owned(),
                model: "nested".to_owned(),
                serial_number: String::new(),
            },
        );
        let mode = Self::mode_for(named.size);
        output.change_current_state(Some(mode), Some(Transform::Normal), None, None);
        output.set_preferred(mode);
        let global = output.create_global::<Compositor>(display);
        Self {
            output,
            preferred,
            follows_window: preferred == PreferredSize::Window,
            global: Some(global),
            image: None,
            textures: RenderCaches::default(),
            shown: FrameCounter::default(),
        }
    }

    /// Returns whether it is on: clients see it, and it is drawn.
    pub(super) const fn is_enabled(&self) -> bool {
        self.global.is_some()
    }

    /// Returns what was last drawn on it, if anything was.
    pub(super) fn texture(&self) -> Option<&GlesTexture> {
        self.image.as_ref().map(|image| &image.texture)
    }

    /// Turns it on or off on `display`.
    pub(super) fn set_enabled(&mut self, is_enabled: bool, display: &DisplayHandle) {
        if is_enabled == self.is_enabled() {
            return;
        }
        if let Some(global) = self.global.take() {
            display.remove_global::<Compositor>(global);
        } else {
            self.global = Some(self.output.create_global::<Compositor>(display));
        }
    }

    /// Gives it the mode of `size`, or without one the size it prefers in a
    /// `window` this large.
    pub(super) fn set_size(
        &mut self,
        size: Option<Size<i32, Physical>>,
        window: Size<i32, Physical>,
    ) {
        self.follows_window = size.is_none() && self.preferred == PreferredSize::Window;
        let size = size.unwrap_or(match self.preferred {
            PreferredSize::Window => window,
            PreferredSize::Fixed(size) => size,
        });
        self.change_mode(size);
    }

    /// Follows the host window having become `window` large.
    pub(super) fn window_resized(&self, window: Size<i32, Physical>) {
        if self.preferred == PreferredSize::Window {
            self.output.set_preferred(Self::mode_for(window));
        }
        if self.follows_window {
            self.change_mode(window);
        }
    }

    /// Draws what `source` shows on it; none if it has no size.
    ///
    /// # Errors
    ///
    /// Returns an error if its image could not be made or drawn into.
    pub(super) fn draw(
        &mut self,
        renderer: &mut GlesRenderer,
        source: &dyn PictureSource,
        tickets: &mut PresentationTickets,
    ) -> Result<Option<NestedFrame>, RenderError> {
        // The key is the render thread's, which draws none of these.
        let Some(input) = frame_input(source, &self.output, OutputKey::new(0)) else {
            return Ok(None);
        };
        // The window shows the output as a person facing it sees it, so what a
        // turned one draws is not turned.
        let view = OutputView {
            size: input.view.transform.transform_size(input.view.size),
            scale: input.view.scale,
            transform: Transform::Normal,
        };
        if view.size.is_empty() {
            return Ok(None);
        }
        let (image, age) = match &mut self.image {
            Some(image) if image.view == view => (image, Self::IMAGE_AGE),
            slot => (
                slot.insert(OutputImage::new(renderer, view)?),
                Self::NEW_IMAGE_AGE,
            ),
        };
        let clipped = input.picture.clipped_surfaces();
        let elements = input
            .picture
            .realize(&mut Realizer::new(renderer, &mut self.textures));
        let mut framebuffer = renderer
            .bind(&mut image.texture)
            .map_err(RenderError::NestedImage)?;
        let mut drawn = image
            .damage_tracker
            .render_output(
                renderer,
                &mut framebuffer,
                age,
                &elements,
                scene::BACKGROUND_COLOR,
            )
            .map_err(RenderError::Draw)?;
        clipped.add_to(&mut drawn.states);
        // The host shows the frame when it will; it does not say when.
        let ticket = tickets.issue();
        let interval = presentation::frame_interval(&self.output);
        Ok(Some(NestedFrame {
            has_changed: drawn.damage.is_some(),
            report: FrameReport {
                output: self.output.clone(),
                states: drawn.states,
                ticket: Some(ticket),
                dmabuf_feedback: None,
            },
            shown: self.shown.shown_now(interval, ticket),
        }))
    }

    /// Frees textures cached for client buffers that no longer exist.
    pub(super) fn release_unused_textures(&mut self) {
        self.textures.drop_dead();
    }

    /// Makes it `size` large, if it is not.
    fn change_mode(&self, size: Size<i32, Physical>) {
        let mode = Self::mode_for(size);
        if self.output.current_mode() != Some(mode) {
            self.output
                .change_current_state(Some(mode), None, None, None);
        }
    }

    /// Returns the mode of an output of `size`.
    const fn mode_for(size: Size<i32, Physical>) -> Mode {
        Mode {
            size,
            refresh: Self::REFRESH_MILLIHERTZ,
        }
    }
}

impl OutputImage {
    /// Makes an image for an output laid out as `view`.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU has no room for it.
    fn new(renderer: &mut GlesRenderer, view: OutputView) -> Result<Self, RenderError> {
        let size = (view.size.w, view.size.h).into();
        Ok(Self {
            texture: renderer
                .create_buffer(Fourcc::Argb8888, size)
                .map_err(RenderError::NestedImage)?,
            damage_tracker: OutputDamageTracker::new(view.size, view.scale, view.transform),
            view,
        })
    }
}
