//! Taking a screenshot.
//!
//! It draws it now, reads its pixels once the GPU has them, and has a thread
//! encode and save it.
//!
//! These are `Compositor` methods because the steps call back into the
//! compositor's backend, outputs and mailbox (DESIGN.md, R-M2); the screenshot's
//! own data and file naming are in [`crate::screenshot`].

use std::path::PathBuf;

use jiff::ZonedDateTime;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::Output;
use smithay::utils::{Logical, Rectangle, Transform};

use crate::Compositor;
use crate::backend::{PendingCapture, Readiness};
use crate::capture::{CaptureError, CaptureView, CapturedPointer};
use crate::log_fields;
use crate::not_done::NotDone;
use crate::notifications::{Notification, NotificationKind};
use crate::outputs::Outputs;
use crate::scene::WindowPart;
use crate::screenshot::{self, OutputShot, Screenshot, ScreenshotError, ScreenshotTarget, Shots};
use crate::window_manager::WindowId;

/// Why a screenshot could not be drawn or read.
#[derive(Debug, thiserror::Error)]
enum ShootError {
    /// A window was asked for and none is focused.
    #[error("no window is focused")]
    NoFocusedWindow,

    /// Drawing the image or reading its pixels failed.
    #[error("could not capture the image")]
    Capture(#[from] CaptureError),
}

impl Compositor {
    /// Takes a screenshot of `target` (of `window`, for the window ones)
    /// and saves it in `directory`, or the default one. Nothing here waits
    /// for the GPU or encodes an image: the pixels are asked for now, read
    /// once the GPU has them, and encoded and written by a thread, as a stall
    /// holds up everything, a key's release among it, and a program
    /// repeating the key until it sees that repeats it.
    ///
    /// # Errors
    ///
    /// Returns an error if there is nothing to shoot; one in saving it comes
    /// later, as a notification.
    pub(crate) fn take_screenshot(
        &mut self,
        target: ScreenshotTarget,
        directory: Option<&str>,
        window: Option<WindowId>,
    ) -> Result<(), NotDone> {
        let bounds = self.pointer_output_bounds();
        let pending = match self.begin_shoot(target, window) {
            Ok(pending) => pending,
            Err(error) => {
                self.screenshot_notification("Screenshot not saved", String::new(), bounds);
                return Err(NotDone::Failed(format!(
                    "the screenshot was not taken: {}",
                    log_fields::error_chain(&error)
                )));
            }
        };
        let home = vaht_ipc::places::home().unwrap_or_default();
        let pictures = std::env::var_os(screenshot::PICTURES_VARIABLE)
            .map(PathBuf::from)
            .or_else(|| {
                let user_dirs =
                    vaht_ipc::places::base_directories().get_config_file("user-dirs.dirs")?;
                let text = std::fs::read_to_string(user_dirs).ok()?;
                Screenshot::pictures_in_user_dirs(&text, &home)
            });
        let directory = Screenshot::directory(
            directory,
            self.config.settings.screenshots.directory.as_deref(),
            pictures,
            &home,
        );
        let file_name = Screenshot::file_name(&ZonedDateTime::now());
        let job = ScreenshotJob {
            target,
            bounds,
            directory,
            file_name,
            pending,
        };
        let readiness = job.pending.readiness();
        self.when_capture_done("a screenshot's pixels", readiness, move |state| {
            state.finish_screenshot(job);
        });
        Ok(())
    }

    /// Reads the pixels of `job`'s screenshot, and has a thread encode and
    /// save it.
    ///
    /// The GPU has had a frame to deliver them.
    fn finish_screenshot(&mut self, job: ScreenshotJob) {
        let ScreenshotJob {
            target,
            bounds,
            directory,
            file_name,
            pending,
        } = job;
        let shots = match self.finish_shoot(pending) {
            Ok(shots) => shots,
            Err(error) => {
                tracing::warn!(
                    %target,
                    error = log_fields::error_chain(&error),
                    "screenshot not saved"
                );
                self.screenshot_notification("Screenshot not saved", String::new(), bounds);
                return;
            }
        };
        let mailbox = self.mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("screenshot".to_owned())
            .spawn(move || {
                let result = shots
                    .into_screenshot()
                    .and_then(|shot| shot.save(&directory, &file_name));
                let saved = SavedScreenshot {
                    target,
                    bounds,
                    result,
                };
                // The compositor having stopped, there is no one to tell.
                if !mailbox.post("a screenshot's result", move |state| {
                    state.report_screenshot(saved);
                }) {
                    tracing::debug!("the screenshot was saved after vaht stopped");
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%target, %error, "screenshot not saved");
            self.screenshot_notification("Screenshot not saved", String::new(), bounds);
        }
    }

    /// Tells the person about a screenshot taken of the output covering
    /// `bounds`.
    fn screenshot_notification(
        &mut self,
        summary: &str,
        body: String,
        bounds: Rectangle<i32, Logical>,
    ) {
        self.notify(Notification {
            kind: NotificationKind::Screenshot,
            summary: summary.to_owned(),
            body,
            level: None,
            shown_for: None,
            bounds,
        });
    }

    /// Tells the person how a screenshot's saving went.
    fn report_screenshot(&mut self, saved: SavedScreenshot) {
        let SavedScreenshot {
            target,
            bounds,
            result,
        } = saved;
        match result {
            Ok(path) => {
                tracing::info!(%target, path = %path.display(), "screenshot saved");
                self.screenshot_notification(
                    "Screenshot saved",
                    path.display().to_string(),
                    bounds,
                );
            }
            Err(error) => {
                tracing::warn!(
                    %target,
                    error = log_fields::error_chain(&error),
                    "screenshot not saved"
                );
                self.screenshot_notification("Screenshot not saved", String::new(), bounds);
            }
        }
    }

    /// Draws what `target` shows as the screen shows it now, and asks for the
    /// pixels without waiting for them.
    ///
    /// What it shows is the focused `window` alone, or the outputs it names
    /// laid out as they are.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person: no window is focused, or an image
    /// could not be drawn.
    fn begin_shoot(
        &mut self,
        target: ScreenshotTarget,
        window: Option<WindowId>,
    ) -> Result<PendingShots, ShootError> {
        let part = match target {
            ScreenshotTarget::Window => Some(WindowPart::Content),
            ScreenshotTarget::FramedWindow => Some(WindowPart::Framed),
            ScreenshotTarget::All | ScreenshotTarget::Output => None,
        };
        if let Some(part) = part {
            let view = window
                .and_then(|id| self.window_capture_view(id, part))
                .ok_or(ShootError::NoFocusedWindow)?;
            let image = self.with_capture_scene(CapturedPointer::Hidden, |backend, scene| {
                backend.begin_capture(scene, &view)
            })?;
            return Ok(PendingShots::Window(image));
        }
        let outputs: Vec<Output> = if target == ScreenshotTarget::Output {
            vec![
                self.outputs
                    .at(self.pointer_location())
                    .unwrap_or_else(|| self.outputs.primary())
                    .clone(),
            ]
        } else {
            self.outputs.iter().cloned().collect()
        };
        let mut parts = Vec::with_capacity(outputs.len());
        for output in outputs {
            let view = CaptureView::Output(output.clone());
            let image = self.with_capture_scene(CapturedPointer::Hidden, |backend, scene| {
                backend.begin_capture(scene, &view)
            })?;
            parts.push(PendingOutput {
                image,
                area: Outputs::geometry(&output),
                scale: output.current_scale().fractional_scale(),
                transform: output.current_transform(),
            });
        }
        Ok(PendingShots::Outputs(parts))
    }

    /// Reads the pixels of what [`Self::begin_shoot`] drew.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person.
    fn finish_shoot(&mut self, pending: PendingShots) -> Result<Shots, ShootError> {
        match pending {
            PendingShots::Window(image) => self
                .backend
                .finish_capture(image)
                .map(Shots::Window)
                .map_err(ShootError::from),
            PendingShots::Outputs(parts) => parts
                .into_iter()
                .map(|part| {
                    Ok(OutputShot {
                        image: self.backend.finish_capture(part.image)?,
                        area: part.area,
                        scale: part.scale,
                        transform: part.transform,
                    })
                })
                .collect::<Result<_, ShootError>>()
                .map(Shots::Outputs),
        }
    }
}

/// A screenshot drawn, whose pixels are on their way.
enum PendingShots {
    /// A window's.
    Window(PendingCapture),
    /// Each output's.
    Outputs(Vec<PendingOutput>),
}

impl PendingShots {
    /// Returns what is waited for before all of it is drawn.
    ///
    /// That is its last part, drawn after the others by the same renderer.
    fn readiness(&self) -> Readiness {
        match self {
            Self::Window(image) => image.readiness(),
            Self::Outputs(parts) => parts.last().map_or_else(
                || Readiness::Gpu(SyncPoint::signaled()),
                |part| part.image.readiness(),
            ),
        }
    }
}

/// One output's part of a screenshot on its way.
struct PendingOutput {
    /// Its pixels.
    image: PendingCapture,
    /// Where the output is in the layout, in logical pixels.
    area: Rectangle<i32, Logical>,
    /// How much larger than logical pixels its image is.
    scale: f64,
    /// How its output is turned.
    transform: Transform,
}

/// A screenshot taken and waiting for its pixels.
struct ScreenshotJob {
    /// What was shot.
    target: ScreenshotTarget,
    /// Where on the screens to say how it went.
    bounds: Rectangle<i32, Logical>,
    /// Where it is saved.
    directory: PathBuf,
    /// What it is called.
    file_name: String,
    /// Its pixels, on their way.
    pending: PendingShots,
}

/// How saving a screenshot went, as its thread reports it.
#[derive(Debug)]
struct SavedScreenshot {
    /// What was shot.
    target: ScreenshotTarget,
    /// Where on the screens to say so.
    bounds: Rectangle<i32, Logical>,
    /// Where it was saved, or why not.
    result: Result<PathBuf, ScreenshotError>,
}
