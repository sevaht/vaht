//! What the areas windows can be placed in are worked out from.
//!
//! They are asked for several times in each pass of the event loop, and
//! differ only when one of these does, so vaht works them out then alone.

use smithay::output::{Output, WeakOutput};
use smithay::utils::{Logical, Rectangle};
use vaht_ipc::WorkspaceNumber;

use super::Compositor;
use crate::layers::OutputLayers;
use crate::outputs::Outputs;
use crate::taskbar::{Taskbar, TaskbarRoom};

/// Everything that decides where windows can be placed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AreaInputs {
    /// Which configuration is in effect, by its number.
    configuration: u64,
    /// The workspace shown.
    workspace: WorkspaceNumber,
    /// Each output, the primary one first.
    outputs: Vec<OutputInputs>,
    /// What room each taskbar takes.
    taskbars: Vec<TaskbarRoom>,
}

/// What an output decides of them.
#[derive(Debug, Clone, PartialEq)]
struct OutputInputs {
    /// The output.
    output: WeakOutput,
    /// The area it covers.
    whole: Rectangle<i32, Logical>,
    /// What panels leave free of it, vaht's taskbar aside.
    usable: Rectangle<i32, Logical>,
}

impl OutputInputs {
    /// Reads what `output` decides.
    fn of(output: &Output) -> Self {
        let whole = Outputs::geometry(output);
        Self {
            output: output.downgrade(),
            whole,
            usable: OutputLayers::new(output, whole).usable_area(),
        }
    }
}

impl AreaInputs {
    /// Reads what decides them in `compositor` now.
    pub(super) fn of(compositor: &Compositor) -> Self {
        let workspace = compositor.window_manager.current_workspace().number();
        Self {
            configuration: compositor.config_state.generation,
            workspace: WorkspaceNumber::new(workspace),
            outputs: compositor.outputs.iter().map(OutputInputs::of).collect(),
            taskbars: compositor.taskbars.iter().map(Taskbar::room).collect(),
        }
    }
}
