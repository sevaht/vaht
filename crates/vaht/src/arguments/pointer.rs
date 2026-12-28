//! `vaht pointer`: where the pointer is, and moving it and pressing its
//! buttons as a mouse would.

use std::num::NonZeroU32;
use std::time::Duration;

use vaht_ipc::{Distance, PointerButton, PointerFrame, PointerPlace, Request, Target, WindowMatch};

use super::windows::{joined, parse_match};

/// What `vaht pointer` does; without one, it prints where the pointer is.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum PointerCommand {
    /// Prints where the pointer is: how far right and down, the output, and the
    /// id of the window under it, if there is one.
    Where,
    /// Moves the pointer: `vaht pointer move 640 400 --over 0.8`. It ends once
    /// the pointer is there.
    Move(MoveArguments),
    /// Moves the pointer with a button held: `vaht pointer drag 50% 50%
    /// --output DP-2 --over 1.5`.
    Drag {
        /// The button held.
        #[arg(long, value_enum, default_value_t)]
        button: ButtonArgument,
        /// Where to, and in what time.
        #[command(flatten)]
        to: MoveArguments,
    },
    /// Clicks where the pointer is.
    Click {
        /// The button.
        #[arg(value_enum, default_value_t)]
        button: ButtonArgument,
        /// How many times, each at once after the one before: 2 is a double
        /// click.
        #[arg(long, value_name = "COUNT", default_value_t = NonZeroU32::MIN)]
        times: NonZeroU32,
    },
    /// Presses a button, which stays pressed until `vaht pointer release`.
    Press {
        /// The button.
        #[arg(value_enum, default_value_t)]
        button: ButtonArgument,
    },
    /// Releases a button `vaht pointer press` pressed.
    Release {
        /// The button.
        #[arg(value_enum, default_value_t)]
        button: ButtonArgument,
    },
    /// Turns the wheel: `vaht pointer scroll 3`, or `-3` for up.
    Scroll {
        /// How many notches down.
        #[arg(allow_negative_numbers = true)]
        notches: i32,
    },
}

/// Where the pointer goes, and in what time.
#[derive(Debug, Clone, clap::Args)]
pub struct MoveArguments {
    /// How far right: pixels (`120`), or a share of the width (`50%`).
    #[arg(allow_hyphen_values = true)]
    x: Distance,
    /// How far down: pixels (`12`), or a share of the height (`50%`).
    #[arg(allow_hyphen_values = true)]
    y: Distance,
    /// How long it takes, in seconds: `0.8`. At once without it.
    #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
    over: Option<Duration>,
    /// What the place is within.
    #[command(flatten)]
    within: FrameArguments,
}

/// What a place is within: the layout of the outputs, unless another is given.
#[derive(Debug, Clone, clap::Args)]
#[group(multiple = false)]
pub struct FrameArguments {
    /// Within this output, by connector.
    #[arg(long, value_name = "CONNECTOR")]
    output: Option<String>,
    /// Within this window and its frame, by id (see `vaht windows`).
    #[arg(long, value_name = "ID")]
    window: Option<u64>,
    /// Within the topmost window that matches, with its frame: `--match
    /// app_id=kitty`. Given again, both must hold.
    #[arg(long = "match", value_name = "KEY=VALUE", value_parser = parse_match)]
    matching: Vec<WindowMatch>,
    /// So far from where the pointer is.
    #[arg(long)]
    from_here: bool,
}

/// A button, as the command line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ButtonArgument {
    /// The left button.
    #[default]
    Left,
    /// The middle button.
    Middle,
    /// The right button.
    Right,
    /// The back button on the side.
    Back,
    /// The forward button on the side.
    Forward,
}

/// Reads a time in seconds, such as `0.8`.
fn parse_seconds(text: &str) -> Result<Duration, String> {
    text.parse()
        .ok()
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .ok_or_else(|| "write seconds, such as 0.8".to_owned())
}

impl PointerCommand {
    /// Returns the requests that do it, to be made one after the other.
    #[must_use]
    pub fn to_requests(&self) -> Vec<Request> {
        match self {
            Self::Where => vec![Request::Pointer {}],
            Self::Move(to) => vec![to.to_request(None)],
            Self::Drag { button, to } => vec![to.to_request(Some((*button).into()))],
            Self::Click { button, times } => {
                let button = PointerButton::from(*button);
                (0..times.get())
                    .flat_map(|_| {
                        [
                            Request::PressPointer { button },
                            Request::ReleasePointer { button },
                        ]
                    })
                    .collect()
            }
            Self::Press { button } => vec![Request::PressPointer {
                button: (*button).into(),
            }],
            Self::Release { button } => vec![Request::ReleasePointer {
                button: (*button).into(),
            }],
            Self::Scroll { notches } => vec![Request::ScrollPointer { notches: *notches }],
        }
    }
}

impl MoveArguments {
    /// Returns the request that moves the pointer there, `holding` a button or
    /// none.
    fn to_request(&self, holding: Option<PointerButton>) -> Request {
        let over = self.over.unwrap_or_default();
        Request::MovePointer {
            to: PointerPlace {
                x: self.x,
                y: self.y,
                within: self.within.frame(),
            },
            // Longer than a u64 of milliseconds is as good as for ever.
            over_milliseconds: u64::try_from(over.as_millis()).unwrap_or(u64::MAX),
            holding,
        }
    }
}

impl FrameArguments {
    /// Returns it as the protocol writes it.
    fn frame(&self) -> PointerFrame {
        if let Some(connector) = &self.output {
            PointerFrame::Output(connector.clone())
        } else if let Some(id) = self.window {
            PointerFrame::Window(Target::Id(id))
        } else if let Some(matching) = joined(&self.matching) {
            PointerFrame::Window(Target::Match(matching))
        } else if self.from_here {
            PointerFrame::Pointer
        } else {
            PointerFrame::Layout
        }
    }
}

impl From<ButtonArgument> for PointerButton {
    fn from(button: ButtonArgument) -> Self {
        match button {
            ButtonArgument::Left => Self::Left,
            ButtonArgument::Middle => Self::Middle,
            ButtonArgument::Right => Self::Right,
            ButtonArgument::Back => Self::Back,
            ButtonArgument::Forward => Self::Forward,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::fraction("0.8", Some(800))]
    #[case::whole("2", Some(2000))]
    #[case::negative("-1", None)]
    #[case::endless("inf", None)]
    #[case::word("soon", None)]
    fn a_time_is_read_in_seconds(#[case] written: &str, #[case] milliseconds: Option<u64>) {
        assert_eq!(
            parse_seconds(written).ok(),
            milliseconds.map(Duration::from_millis)
        );
    }
}
