//! Running without a screen: frames are drawn in memory by the software
//! renderer on the render thread, paced like a 60 Hz display, on one output
//! or as many as [`HeadlessBackend::OUTPUTS_VARIABLE`] asks for.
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
use super::{BackendError, FrameReport, PendingCapture, RenderError, RenderPass};
use crate::Compositor;
use crate::capture::{CaptureError, CaptureView, CapturedImage};
use crate::color::ImageDescription;
use crate::config::OutputMode;
use crate::mailbox::Mailbox;
use crate::outputs::{OutputControl, Outputs};
use crate::render::{
    CaptureRequest, FrameDone, FrameId, FrameInput, HeadlessRenderer, OutputKey, OutputView,
    RenderRequest, RenderThread,
};
use crate::resources::ResourceLedger;
use crate::scene::PictureSource;

/// Outputs that exist only in memory.
pub(crate) struct HeadlessBackend {
    /// The thread that draws.
    thread: RenderThread,
    /// The outputs, in the order found; at least one at start.
    screens: Vec<Screen>,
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
    next_capture: u64,
    /// The captures the render thread drew, until they are taken.
    finished_captures: HashMap<u64, Result<CapturedImage, CaptureError>>,
}

/// One in-memory output.
struct Screen {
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
    /// The environment variable that sets the outputs' sizes, such as
    /// `1920x1080,1280x1024` for two (`HEADLESS-1` and `HEADLESS-2`); one
    /// output of [`Self::DEFAULT_SIZE`] without it.
    pub(crate) const OUTPUTS_VARIABLE: &str = "VAHT_HEADLESS_OUTPUTS";

    /// The environment variable naming a file of outputs (see
    /// [`hotplug`]): the outputs at start, and rewriting it plugs and
    /// unplugs them. It takes the place of [`Self::OUTPUTS_VARIABLE`].
    pub(crate) const OUTPUTS_FILE_VARIABLE: &str = "VAHT_HEADLESS_OUTPUTS_FILE";

    /// An output's width and height unless asked otherwise: a common
    /// desktop resolution, so clients size themselves as they would on a
    /// real display.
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
        let thread = RenderThread::spawn(ledger, mailbox, |handle, ledger, mailbox| {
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
            screens: Vec::new(),
            next_key: 0,
            _output_file_watch: output_file,
            display: display.clone(),
            wanted: None,
            is_change_sent: false,
            next_capture: 0,
            finished_captures: HashMap::new(),
        };
        for (name, size) in list.outputs() {
            backend.add_screen(name.clone(), *size);
        }
        if backend.screens.is_empty() {
            backend.add_screen("HEADLESS-1".to_owned(), Self::DEFAULT_SIZE.into());
        }
        Ok(backend)
    }

    /// Makes the output `name` of `size`, advertises it, and has the render
    /// thread draw it.
    fn add_screen(&mut self, name: String, size: Size<i32, Physical>) -> Output {
        let key = OutputKey::new(self.next_key);
        self.next_key += 1;
        let screen = Screen::new(name, key, size, &self.display);
        let output = screen.output.clone();
        self.thread.send(RenderRequest::AddOutput {
            key,
            size,
            refresh: Self::REFRESH_MILLIHERTZ,
        });
        self.screens.push(screen);
        output
    }

    /// Returns the outputs `sizes` (as [`Self::OUTPUTS_VARIABLE`] gives
    /// them) ask for, named `HEADLESS-1` on; none, with a warning, for
    /// sizes it cannot read.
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
            .screens
            .split_first()
            .expect("the headless backend starts with an output");
        Outputs::in_a_row(
            first.output.clone(),
            rest.iter().map(|screen| screen.output.clone()).collect(),
        )
    }

    /// Makes the outputs the ones the file at `path` lists now, and
    /// returns what changed.
    pub(crate) fn reread_output_file(&mut self, path: &Path) -> Vec<OutputEvent> {
        let list = Self::read_output_file(path);
        let current: Vec<_> = self
            .screens
            .iter()
            .map(|screen| (screen.output.name(), screen.preferred))
            .collect();
        let changes = list.changes_from(&current);
        let mut events = Vec::new();
        for name in &changes.removed {
            if let Some(index) = self
                .screens
                .iter()
                .position(|screen| screen.output.name() == *name)
            {
                let mut screen = self.screens.remove(index);
                if let Some(global) = screen.global.take() {
                    self.display.remove_global::<Compositor>(global);
                }
                self.thread.send(RenderRequest::RemoveOutput(screen.key));
                events.push(OutputEvent::Disconnected(screen.output));
            }
        }
        for (name, size) in changes.added {
            events.push(OutputEvent::Connected(self.add_screen(name, size)));
        }
        for (name, size) in changes.resized {
            if let Some(screen) = self
                .screens
                .iter_mut()
                .find(|screen| screen.output.name() == name)
            {
                screen.preferred = size;
                let mode = Mode {
                    size,
                    refresh: Self::REFRESH_MILLIHERTZ,
                };
                screen.output.set_preferred(mode);
                events.push(OutputEvent::Changed(screen.output.clone()));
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
                    let output = &self.screen_by_key(key)?.output;
                    let size = output.current_mode()?.size;
                    Some(FrameInput {
                        key,
                        view: OutputView {
                            size,
                            scale: output.current_scale().fractional_scale(),
                            transform: output.current_transform(),
                        },
                        picture: source.output_picture(output, ImageDescription::of_output(output)),
                    })
                })
                .collect();
            self.thread.send(RenderRequest::Frame { frame, outputs });
        }
        RenderPass {
            drawn: Vec::new(),
            reports: Vec::new(),
            shown: Vec::new(),
            result: Ok(()),
        }
    }

    /// Returns what a drawn frame says, as a pass.
    pub(crate) fn drawn(&self, done: FrameDone) -> RenderPass {
        let (mut drawn, mut reports, mut shown) = (Vec::new(), Vec::new(), Vec::new());
        for output in done.outputs {
            let Some(screen) = self.screen_by_key(output.key) else {
                continue;
            };
            drawn.push(screen.output.clone());
            reports.push(FrameReport {
                output: screen.output.clone(),
                states: output.states,
                ticket: Some(output.ticket),
                dmabuf_feedback: None,
            });
            shown.push(output.shown);
        }
        RenderPass {
            drawn,
            reports,
            shown,
            result: done
                .failure
                .map_or(Ok(()), |message| Err(RenderError::Hardware(message))),
        }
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
        let ticket = self.next_capture;
        self.next_capture += 1;
        let request = CaptureRequest {
            ticket,
            picture: view.picture(source),
            shape,
        };
        if !self.thread.send(RenderRequest::Capture(Box::new(request))) {
            return Err(CaptureError::Draw("the render thread is gone".to_owned()));
        }
        Ok(PendingCapture::remote(ticket))
    }

    /// Keeps the image of capture `ticket`, drawn by the render thread.
    pub(crate) fn capture_done(
        &mut self,
        ticket: u64,
        result: Result<CapturedImage, CaptureError>,
    ) {
        self.finished_captures.insert(ticket, result);
    }

    /// Returns the image of capture `ticket`, if it is done.
    pub(crate) fn take_capture(&mut self, ticket: u64) -> Result<CapturedImage, CaptureError> {
        self.finished_captures
            .remove(&ticket)
            .unwrap_or_else(|| Err(CaptureError::Draw("the capture was not drawn".to_owned())))
    }

    /// Puts `output`'s pretend monitor to sleep (`is_on` false) or wakes
    /// it: asleep, it is not drawn, and nothing on it is told to draw.
    pub(crate) fn set_power(&mut self, output: &Output, is_on: bool) {
        if let Some(screen) = self.screen_mut(output) {
            let key = screen.key;
            self.thread.send(RenderRequest::SetPower { key, is_on });
        }
    }

    /// Returns the screen `output` is.
    fn screen_mut(&mut self, output: &Output) -> Option<&mut Screen> {
        self.screens
            .iter_mut()
            .find(|screen| screen.output == *output)
    }

    /// Returns the screen the render thread knows as `key`.
    fn screen_by_key(&self, key: OutputKey) -> Option<&Screen> {
        self.screens.iter().find(|screen| screen.key == key)
    }
}

impl OutputControl for HeadlessBackend {
    fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
        let display = self.display.clone();
        let Some(screen) = self.screen_mut(output) else {
            return;
        };
        match (is_enabled, screen.global.take()) {
            (true, None) => {
                screen.global = Some(output.create_global::<Compositor>(&display));
            }
            (false, Some(global)) => display.remove_global::<Compositor>(global),
            (true, Some(global)) => screen.global = Some(global),
            (false, None) => {}
        }
        let key = screen.key;
        self.thread
            .send(RenderRequest::SetEnabled { key, is_enabled });
    }

    fn set_transform(&mut self, output: &Output, transform: Transform) {
        output.change_current_state(None, Some(transform), None, None);
    }

    fn set_mode(&mut self, output: &Output, mode: Option<OutputMode>) {
        let Some(screen) = self.screen_mut(output) else {
            return;
        };
        let size = mode.map_or(screen.preferred, |mode| {
            Size::from((mode.width, mode.height))
        });
        let refresh = mode
            .and_then(|mode| mode.refresh_millihertz)
            .unwrap_or(Self::REFRESH_MILLIHERTZ);
        let wanted = Mode { size, refresh };
        if output.current_mode() == Some(wanted) {
            return;
        }
        let key = screen.key;
        output.add_mode(wanted);
        output.change_current_state(Some(wanted), None, None, None);
        self.thread
            .send(RenderRequest::Resize { key, size, refresh });
    }
}

impl Screen {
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
            .field("screens", &self.screens.len())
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
