//! `vaht-audio`: the default audio sink, cycled by a key and set by the
//! output profile applied.
//!
//! vaht manages the monitors; which speakers or headphones sound is the
//! sound server's business, so it is a program of its own. A profile of
//! `outputs.toml` may list the sinks it prefers, as regular expressions on
//! their names, in `audio`:
//!
//! ```toml
//! [[profile]]
//! name = "office"
//! audio = ['alsa_output\.pci-.*\.analog-stereo', 'alsa_output\.usb-.*']
//! ```
//!
//! `vaht-audio for-profile` (run by vaht as a profile is applied) sets the
//! default sink to the first of those that matches, and `vaht-audio cycle`
//! (on a key) steps through the sinks they pick, or through all of them
//! where the profile names none. Sinks are found and set with `pactl`, which
//! `PulseAudio` and `PipeWire`'s pulse server both answer.

pub mod arguments;
pub mod backend;
pub mod pattern;
pub mod rules;
pub mod run;
pub mod select;
pub mod terminal;
pub mod watch;

pub mod commands;

pub use arguments::{Arguments, Command};
pub use backend::{Backend, Pactl, Sink};
pub use pattern::PatternChoice;
pub use watch::SinkWatch;
