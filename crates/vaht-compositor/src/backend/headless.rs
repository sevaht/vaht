//! Running without a display.
//!
//! Frames are drawn in memory by the software renderer on the render thread,
//! paced like a 60 Hz display, on one output or as many as
//! [`HeadlessBackend::OUTPUTS_VARIABLE`] asks for.
//!
//! Clients see an ordinary output and receive frame callbacks, so they behave
//! as on a real display. Tests use this to run vaht anywhere, with no GPU and
//! no host compositor.

mod hotplug;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Physical, Size, Transform};

use self::hotplug::{OutputFileWatch, OutputList};
use super::OutputEvent;
use super::{BackendError, PendingCapture, RenderPass};
use crate::Compositor;
use crate::capture::{CaptureError, CaptureView, CapturedImage};
use crate::config::OutputMode;
use crate::mailbox::Mailbox;
use crate::outputs::{OutputControl, Outputs};
use crate::render::RenderTicket;
use crate::render::{
    CaptureRequest, FrameDone, FrameId, HeadlessRenderer, OutputKey, RenderRequest, RenderThread,
};
use crate::resources::ResourceLedger;
use crate::scene::PictureSource;

/// Outputs that exist only in memory.
pub(crate) struct HeadlessBackend {
    /// The thread that draws.
    thread: RenderThread,
    /// The outputs, in the order found; at least one at start.
    held_outputs: Vec<HeadlessOutput>,
    /// The key the next output gets.
    next_key: u32,
    /// The watch on the outputs file, when one names the outputs.
    _output_file_watch: Option<OutputFileWatch>,
    /// Where the outputs' globals are advertised.
    display: DisplayHandle,
    /// The frame the render thread asked pictures for, and the outputs it
    /// asked them of.
    wanted: Option<(FrameId, Vec<OutputKey>)>,
    /// Whether the render thread was told the scene changed since it last
    /// asked for pictures.
    is_change_sent: bool,
    /// The number of the next capture.
    next_capture: RenderTicket,
    /// The captures the render thread drew, until they are taken.
    finished_captures: HashMap<RenderTicket, Result<CapturedImage, CaptureError>>,
}

/// One in-memory output.
struct HeadlessOutput {
    /// The output clients see.
    output: Output,
    /// What the render thread knows it by.
    key: OutputKey,
    /// Its size unless `outputs.toml` sets a mode.
    preferred: Size<i32, Physical>,
    /// Its global while it is on: clients see it, and it is drawn.
    global: Option<GlobalId>,
}

impl HeadlessBackend {
    /// The environment variable that sets the outputs' sizes.
    ///
    /// `1920x1080,1280x1024` gives two (`HEADLESS-1` and `HEADLESS-2`);
    /// without it there is one output of [`Self::DEFAULT_SIZE`].
    pub(crate) const OUTPUTS_VARIABLE: &str = "VAHT_HEADLESS_OUTPUTS";

    /// The environment variable naming a file of outputs (see [`hotplug`]).
    ///
    /// They are the outputs at start, and rewriting it plugs and unplugs them.
    /// It takes the place of [`Self::OUTPUTS_VARIABLE`].
    pub(crate) const OUTPUTS_FILE_VARIABLE: &str = "VAHT_HEADLESS_OUTPUTS_FILE";

    /// An output's width and height unless asked otherwise.
    ///
    /// It is a common desktop resolution, so clients size themselves as they
    /// would on a real display.
    const DEFAULT_SIZE: (i32, i32) = (1920, 1080);

    /// The refresh rate reported, in millihertz.
    const REFRESH_MILLIHERTZ: i32 = 60_000;

    /// The size of an output's gamma ramps, as night-light tools are told;
    /// a headless output's colors are only noted.
    pub(crate) const GAMMA_SIZE: u32 = 256;

    /// Creates the in-memory outputs and advertises them.
    ///
    /// # Errors
    ///
    /// Returns an error if the render thread cannot start.
    pub(crate) fn new(
        handle: &LoopHandle<'static, Compositor>,
        display: &DisplayHandle,
        ledger: &ResourceLedger,
        mailbox: &Mailbox,
    ) -> Result<Self, BackendError> {
        let thread = RenderThread::spawn(ledger, mailbox, |handle, ledger, mailbox, _requests| {
            HeadlessRenderer::new(handle, ledger, mailbox)
        })?;
        let file = std::env::var_os(Self::OUTPUTS_FILE_VARIABLE).map(PathBuf::from);
        let list = match &file {
            Some(path) => Self::read_output_file(path),
            None => Self::list_from_sizes(std::env::var(Self::OUTPUTS_VARIABLE).ok().as_deref()),
        };
        let output_file = file.and_then(|path| {
            OutputFileWatch::start(handle, ledger, &path)
                .inspect_err(|error| tracing::warn!(error, "the outputs file is not watched"))
                .ok()
        });
        let mut backend = Self {
            thread,
            held_outputs: Vec::new(),
            next_key: 0,
            _output_file_watch: output_file,
            display: display.clone(),
            wanted: None,
            is_change_sent: false,
            next_capture: RenderTicket::default(),
            finished_captures: HashMap::new(),
        };
        for (name, size) in list.outputs() {
            backend.add_screen(name.clone(), *size);
        }
        if backend.held_outputs.is_empty() {
            backend.add_screen("HEADLESS-1".to_owned(), Self::DEFAULT_SIZE.into());
        }
        Ok(backend)
    }

    /// Makes the output `name` of `size`, advertises it, and has the render
    /// thread draw it.
    fn add_screen(&mut self, name: String, size: Size<i32, Physical>) -> Output {
        let key = OutputKey::new(self.next_key);
        self.next_key += 1;
        let held_output = HeadlessOutput::new(name, key, size, &self.display);
        let output = held_output.output.clone();
        self.thread.send(RenderRequest::AddOutput {
            key,
            size,
            refresh: Self::REFRESH_MILLIHERTZ,
        });
        self.held_outputs.push(held_output);
        output
    }

    /// Returns the outputs `sizes` ask for, named `HEADLESS-1` on.
    ///
    /// `sizes` is as [`Self::OUTPUTS_VARIABLE`] gives them; none, with a
    /// warning, for sizes it cannot read.
    fn list_from_sizes(sizes: Option<&str>) -> OutputList {
        let Some(sizes) = sizes else {
            return OutputList::default();
        };
        let lines: Vec<String> = sizes
            .split(',')
            .zip(1..)
            .map(|(size, number)| format!("HEADLESS-{number} {}", size.trim()))
            .collect();
        OutputList::parse(&lines.join("\n")).unwrap_or_else(|error| {
            tracing::warn!(
                variable = Self::OUTPUTS_VARIABLE,
                value = sizes,
                error,
                "not a list of sizes such as 1920x1080,1280x1024; one output it is"
            );
            OutputList::default()
        })
    }

    /// Reads the outputs file at `path`; none, with a warning, if it
    /// cannot be read.
    fn read_output_file(path: &Path) -> OutputList {
        std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| OutputList::parse(&text))
            .unwrap_or_else(|error| {
                tracing::warn!(path = %path.display(), error, "the outputs file is not usable");
                OutputList::default()
            })
    }

    /// Returns the outputs, laid out side by side.
    ///
    /// # Panics
    ///
    /// Never: the backend starts with an output, and this is asked at
    /// start.
    pub(crate) fn outputs(&self) -> Outputs {
        let (first, rest) = self
            .held_outputs
            .split_first()
            .expect("the headless backend starts with an output");
        Outputs::in_a_row(
            first.output.clone(),
            rest.iter()
                .map(|held_output| held_output.output.clone())
                .collect(),
        )
    }

    /// Makes the outputs the ones the file at `path` lists now, and
    /// returns what changed.
    pub(crate) fn reread_output_file(&mut self, path: &Path) -> Vec<OutputEvent> {
        let list = Self::read_output_file(path);
        let current: Vec<_> = self
            .held_outputs
            .iter()
            .map(|held_output| (held_output.output.name(), held_output.preferred))
            .collect();
        let changes = list.changes_from(&current);
        let mut events = Vec::new();
        for name in &changes.removed {
            if let Some(index) = self
                .held_outputs
                .iter()
                .position(|held_output| held_output.output.name() == *name)
            {
                let mut held_output = self.held_outputs.remove(index);
                if let Some(global) = held_output.global.take() {
                    self.display.remove_global::<Compositor>(global);
                }
                self.thread
                    .send(RenderRequest::RemoveOutput(held_output.key));
                events.push(OutputEvent::Disconnected(held_output.output));
            }
        }
        for (name, size) in changes.added {
            events.push(OutputEvent::Connected(self.add_screen(name, size)));
        }
        for (name, size) in changes.resized {
            if let Some(held_output) = self
                .held_outputs
                .iter_mut()
                .find(|held_output| held_output.output.name() == name)
            {
                held_output.preferred = size;
                let mode = Mode {
                    size,
                    refresh: Self::REFRESH_MILLIHERTZ,
                };
                held_output.output.set_preferred(mode);
                events.push(OutputEvent::Changed(held_output.output.clone()));
            }
        }
        events
    }

    /// Tells the render thread the scene changed, unless it was told and
    /// has not asked for pictures since.
    pub(crate) fn schedule_render(&mut self) {
        if !self.is_change_sent {
            self.is_change_sent = self.thread.send(RenderRequest::SceneChanged);
        }
    }

    /// Frees textures cached for client buffers that no longer exist.
    pub(crate) fn release_unused_textures(&mut self) {
        self.thread.send(RenderRequest::ReleaseUnusedTextures);
    }

    /// Asks the render thread to stall for `duration`.
    pub(crate) fn stall_render(&mut self, duration: std::time::Duration) {
        self.thread.send(RenderRequest::Stall(duration));
    }

    /// Notes that the render thread wants the pictures of `frame`, for the
    /// outputs `outputs`.
    pub(crate) fn pictures_wanted(&mut self, frame: FrameId, outputs: Vec<OutputKey>) {
        self.is_change_sent = false;
        self.wanted = Some((frame, outputs));
    }

    /// Sends the render thread the pictures it asked for. Nothing is
    /// drawn yet: [`Self::drawn`] follows when it is.
    pub(crate) fn render(&mut self, source: &dyn PictureSource) -> RenderPass {
        if let Some((frame, keys)) = self.wanted.take() {
            let outputs = keys
                .into_iter()
                .filter_map(|key| {
                    let held_output = self.held_output_by_key(key)?;
                    crate::render::frame_input(source, &held_output.output, key)
                })
                .collect();
            self.thread.send(RenderRequest::Frame { frame, outputs });
        }
        RenderPass::none()
    }

    /// Returns what a drawn frame says, as a pass.
    pub(crate) fn drawn(&self, done: FrameDone) -> RenderPass {
        RenderPass::of(done, |key| {
            self.held_output_by_key(key)
                .map(|held_output| held_output.output.clone())
        })
    }

    /// Has the render thread draw `view` for a capture, and tell the
    /// compositor when its image is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the view has no size, or the thread is gone.
    pub(crate) fn begin_capture(
        &mut self,
        source: &dyn PictureSource,
        view: &CaptureView,
    ) -> Result<PendingCapture, CaptureError> {
        let shape = view.shape().ok_or(CaptureError::EmptyOutput)?;
        let ticket = self.next_capture.next();
        let request = CaptureRequest {
            ticket,
            picture: view.picture(source),
            shape,
        };
        if !self.thread.send(RenderRequest::Capture(Box::new(request))) {
            return Err(CaptureError::RenderThreadGone);
        }
        Ok(PendingCapture::remote(ticket))
    }

    /// Keeps the image of capture `ticket`, drawn by the render thread.
    pub(crate) fn capture_done(
        &mut self,
        ticket: RenderTicket,
        result: Result<CapturedImage, CaptureError>,
    ) {
        self.finished_captures.insert(ticket, result);
    }

    /// Returns the image of capture `ticket`, if it is done.
    pub(crate) fn take_capture(
        &mut self,
        ticket: RenderTicket,
    ) -> Result<CapturedImage, CaptureError> {
        self.finished_captures
            .remove(&ticket)
            .unwrap_or_else(|| Err(CaptureError::NotDrawn))
    }

    /// Puts the pretend `output` to sleep (`is_on` false) or wakes it.
    ///
    /// Asleep, it is not drawn, and nothing on it is told to draw.
    pub(crate) fn set_power(&mut self, output: &Output, is_on: bool) {
        if let Some(held_output) = self.held_output_mut(output) {
            let key = held_output.key;
            self.thread.send(RenderRequest::SetPower { key, is_on });
        }
    }

    /// Returns the headless output state of `output`.
    fn held_output_mut(&mut self, output: &Output) -> Option<&mut HeadlessOutput> {
        self.held_outputs
            .iter_mut()
            .find(|held_output| held_output.output == *output)
    }

    /// Returns the output the render thread knows as `key`.
    pub(crate) fn output_for(&self, key: OutputKey) -> Option<Output> {
        self.held_output_by_key(key)
            .map(|held_output| held_output.output.clone())
    }

    /// Returns the output the render thread knows as `key`.
    fn held_output_by_key(&self, key: OutputKey) -> Option<&HeadlessOutput> {
        self.held_outputs
            .iter()
            .find(|held_output| held_output.key == key)
    }
}

impl OutputControl for HeadlessBackend {
    fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
        let display = self.display.clone();
        let Some(held_output) = self.held_output_mut(output) else {
            return;
        };
        match (is_enabled, held_output.global.take()) {
            (true, None) => {
                held_output.global = Some(output.create_global::<Compositor>(&display));
            }
            (false, Some(global)) => display.remove_global::<Compositor>(global),
            (true, Some(global)) => held_output.global = Some(global),
            (false, None) => {}
        }
        let key = held_output.key;
        self.thread
            .send(RenderRequest::SetEnabled { key, is_enabled });
    }

    fn set_transform(&mut self, output: &Output, transform: Transform) {
        output.change_current_state(None, Some(transform), None, None);
    }

    fn set_mode(&mut self, output: &Output, mode: Option<OutputMode>) {
        let Some(held_output) = self.held_output_mut(output) else {
            return;
        };
        let size = mode.map_or(held_output.preferred, |mode| {
            Size::from((mode.width, mode.height))
        });
        let refresh = mode
            .and_then(|mode| mode.refresh_millihertz)
            .unwrap_or(Self::REFRESH_MILLIHERTZ);
        let wanted = Mode { size, refresh };
        if output.current_mode() == Some(wanted) {
            return;
        }
        let key = held_output.key;
        output.add_mode(wanted);
        output.change_current_state(Some(wanted), None, None, None);
        self.thread
            .send(RenderRequest::Resize { key, size, refresh });
    }
}

impl HeadlessOutput {
    /// Creates the output `name` of `size` and advertises it on `display`.
    fn new(
        name: String,
        key: OutputKey,
        size: Size<i32, Physical>,
        display: &DisplayHandle,
    ) -> Self {
        let output = Output::new(
            name,
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "vaht".to_owned(),
                model: "headless".to_owned(),
                serial_number: String::new(),
            },
        );
        let global = output.create_global::<Compositor>(display);
        let mode = Mode {
            size,
            refresh: HeadlessBackend::REFRESH_MILLIHERTZ,
        };
        output.change_current_state(Some(mode), Some(Transform::Normal), None, None);
        output.set_preferred(mode);
        Self {
            output,
            key,
            preferred: size,
            global: Some(global),
        }
    }
}

impl fmt::Debug for HeadlessBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HeadlessBackend")
            .field("held_outputs", &self.held_outputs.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_name_their_outputs_in_order() {
        let list = HeadlessBackend::list_from_sizes(Some("1920x1080, 1280x1024"));
        assert_eq!(
            list.outputs(),
            [
                ("HEADLESS-1".to_owned(), Size::from((1920, 1080))),
                ("HEADLESS-2".to_owned(), Size::from((1280, 1024))),
            ]
        );
        assert_eq!(
            HeadlessBackend::list_from_sizes(Some("1920x0")),
            OutputList::default()
        );
    }
}
