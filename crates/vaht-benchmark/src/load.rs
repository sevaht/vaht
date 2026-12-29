//! The loads a compositor is measured under, and measuring it under each.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::client::{Client, WindowKind};
use crate::compositor::Compositor;
use crate::instance::Instance;
use crate::output_mode::OutputMode;
use crate::results::{Measurement, Run};
use crate::size::Size;
use crate::stage::Stage;

/// What the client's windows do while a compositor is measured.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::VariantArray, strum::Display,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Load {
    /// There are none.
    #[strum(to_string = "no windows")]
    NoWindows,
    /// One changes at every refresh.
    #[strum(to_string = "one changing window")]
    OneChanging,
    /// Several change at every refresh.
    #[strum(to_string = "10 changing windows")]
    ManyChanging,
    /// One that covers the output changes at every refresh, as a game does.
    #[strum(to_string = "a fullscreen window")]
    Fullscreen,
    /// Several are open, and stay as they are.
    #[strum(to_string = "20 still windows")]
    ManyStill,
    /// All have been closed again.
    #[strum(to_string = "all closed again")]
    AllClosed,
}

impl Load {
    /// Returns how many windows there are.
    pub(crate) const fn window_count(self) -> usize {
        match self {
            Self::NoWindows | Self::AllClosed => 0,
            Self::OneChanging | Self::Fullscreen => 1,
            Self::ManyChanging => 10,
            Self::ManyStill => 20,
        }
    }

    /// Returns what the windows cover.
    const fn window_kind(self) -> WindowKind {
        match self {
            Self::Fullscreen => WindowKind::Fullscreen,
            Self::NoWindows
            | Self::OneChanging
            | Self::ManyChanging
            | Self::ManyStill
            | Self::AllClosed => WindowKind::Normal,
        }
    }

    /// Returns whether the windows change at every refresh.
    pub(crate) const fn is_changing(self) -> bool {
        match self {
            Self::OneChanging | Self::ManyChanging | Self::Fullscreen => true,
            Self::NoWindows | Self::ManyStill | Self::AllClosed => false,
        }
    }
}

/// How compositors are measured.
#[derive(Debug, Clone)]
pub(crate) struct Method {
    /// Where they run.
    pub(crate) stage: Stage,
    /// How long each is measured under each load.
    pub(crate) duration: Duration,
}

impl Method {
    /// How long a compositor has, once the windows are as the load says, to be
    /// done with what that started.
    const SETTLING: Duration = Duration::from_secs(2);

    /// Starts `program`, which is `compositor`, measures it under every load,
    /// and ends it. A failure is in what is returned.
    pub(crate) fn measure(&self, compositor: Compositor, program: PathBuf, round: u32) -> Run {
        let mut run = Run::new(compositor, round);
        if let Err(error) = self.try_measure(program, &mut run) {
            run.failure = Some(format!("{error:#}"));
        }
        run
    }

    /// Measures as [`Self::measure`] says, into `run`.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor does not start or stops answering.
    fn try_measure(&self, program: PathBuf, run: &mut Run) -> anyhow::Result<()> {
        let instance = Instance::start(run.compositor, program, &self.stage)?;
        self.measure_running(&instance, run)
            .map_err(|error| anyhow::anyhow!("{error:#}\nit printed last:\n{}", instance.printed()))
    }

    /// Measures the running `instance` under every load, into `run`.
    ///
    /// # Errors
    ///
    /// Returns an error if it stops answering.
    fn measure_running(&self, instance: &Instance, run: &mut Run) -> anyhow::Result<()> {
        let mut client = Client::connect(instance.socket())?;
        client.open_windows(1, WindowKind::Normal)?;
        run.first_window_milliseconds = Some(instance.age().as_secs_f64() * 1000.0);
        client.close_windows()?;
        self.set_output(instance, &mut client, run.compositor)?;
        run.outputs = client.outputs();
        run.buffers = Some(client.buffer_kind());
        for load in <Load as strum::VariantArray>::VARIANTS {
            let measurement = self
                .measure_under(*load, instance, &mut client)
                .with_context(|| format!("measuring with {load}"))?;
            run.measurements.push(measurement);
        }
        Ok(())
    }

    /// Has the compositor show the output and mode that the stage names.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot.
    fn set_output(
        &self,
        instance: &Instance,
        client: &mut Client,
        compositor: Compositor,
    ) -> anyhow::Result<()> {
        let wanted = match &self.stage {
            Stage::Hardware(wanted) => wanted,
            Stage::Desktop { .. } => return Self::set_window_size(instance, client),
        };
        let others: Vec<String> = client
            .outputs()
            .into_iter()
            .map(|output| output.name)
            .filter(|name| *name != wanted.output)
            .collect();
        let offered = match compositor {
            // wlr-randr does not know it, and its own tool takes rounded rates.
            Compositor::KWin => wanted.mode,
            Compositor::Vaht
            | Compositor::Labwc
            | Compositor::Sway
            | Compositor::Hyprland
            | Compositor::Niri => {
                let list = OutputMode::LIST_COMMAND.map(str::to_owned);
                wanted.exact_mode(&instance.run_client(&list)?)?
            }
        };
        instance.run_client(&wanted.command(compositor, &offered, &others))?;
        client.wait_for_output(&wanted.output, &wanted.mode)
    }

    /// Has the compositor's window be [`Stage::WINDOW_SIZE`], where it opened
    /// another.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot.
    fn set_window_size(instance: &Instance, client: &mut Client) -> anyhow::Result<()> {
        let outputs = client.outputs();
        let [only] = outputs.as_slice() else {
            anyhow::bail!("it has not one output, but {outputs:?}");
        };
        if only.mode.size() == Stage::WINDOW_SIZE {
            return Ok(());
        }
        let Size { width, height } = Stage::WINDOW_SIZE;
        let size = format!("{width}x{height}");
        let words = ["wlr-randr", "--output", &only.name, "--custom-mode", &size];
        instance.run_client(&words.map(str::to_owned))?;
        client.wait_for_size(Stage::WINDOW_SIZE)
    }

    /// Measures `instance` with the windows of `client` as `load` says.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor stops answering.
    fn measure_under(
        &self,
        load: Load,
        instance: &Instance,
        client: &mut Client,
    ) -> anyhow::Result<Measurement> {
        client.close_windows()?;
        client.open_windows(load.window_count(), load.window_kind())?;
        if load.is_changing() {
            client.animate();
        }
        client.run_for(Self::SETTLING)?;
        let processes = instance.processes()?;
        client.forget_frames();
        let before = processes.activity()?;
        let measured = client.run_for(self.duration)?;
        let after = processes.activity()?;
        Ok(Measurement {
            load,
            activity: after.rate_since(&before, measured),
            memory: processes.memory()?,
            frames: load
                .is_changing()
                .then(|| client.frames(measured))
                .flatten(),
        })
    }
}
