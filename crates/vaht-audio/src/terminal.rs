//! Writing to the terminal: what the commands print, and what they say went
//! wrong.

use std::io::Write as _;

/// Writes `text` to standard output; a closed pipe is not an error.
pub fn print(text: &str) {
    // Nothing useful can be done if the reader went away.
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

/// Writes `message` on a line of its own to standard error, led by the
/// program's name.
pub fn say(message: &str) {
    // Nothing useful can be done if the reader went away.
    let _ = writeln!(std::io::stderr().lock(), "vaht-audio: {message}");
}
