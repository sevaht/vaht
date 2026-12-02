//! Issue 10: cosmic-text logs a line for every layout when no default sans
//! font matches.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};

use super::{Verdict, log_lines, report, start_log_capture};

/// How many lines of text the probe lays out.
const LINES: usize = 12;

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn laying_out_text_with_no_default_sans_font() {
    start_log_capture();
    let mut fonts = FontSystem::new();
    // A default that does not exist, whatever this machine has installed.
    fonts
        .db_mut()
        .set_sans_serif_family("A Font That Is Not Installed");
    let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.0, 16.0));
    for line in 0..LINES {
        buffer.set_text(
            &format!("probe line {line}"),
            &Attrs::new().family(Family::SansSerif),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut fonts, false);
    }
    let seen = log_lines()
        .iter()
        .filter(|line| line.contains("No default font match"))
        .count();
    if seen >= LINES {
        report(
            10,
            Verdict::Reproduced,
            &format!("{seen} log lines for {LINES} layouts"),
        );
    } else if seen > 0 {
        report(
            10,
            Verdict::Gone,
            &format!("{seen} log lines for {LINES} layouts: no longer one for each"),
        );
    } else {
        report(
            10,
            Verdict::Inconclusive,
            "no \"No default font match\" line at all: the message may have changed",
        );
    }
}
