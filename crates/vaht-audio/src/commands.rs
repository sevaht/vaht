//! What each command does, against any [`Backend`].

use anyhow::Result;
use regex::Regex;

use crate::backend::Backend;
use crate::select;

/// Returns the sinks as lines, the default one marked `*`.
///
/// # Errors
///
/// Returns an error if the sound server cannot be asked.
pub fn list(backend: &dyn Backend) -> Result<String> {
    use std::fmt::Write as _;

    let default = backend.default_sink()?;
    let mut lines = String::new();
    for sink in backend.sinks()? {
        let mark = if sink.name == default { '*' } else { ' ' };
        writeln!(lines, "{mark} {}", sink.name).expect("writing to a String cannot fail");
    }
    Ok(lines)
}

/// Makes the default sink the next of those `rules` pick (every sink, with no
/// rules or none matching).
///
/// Returns its name, or none if there is no sink.
///
/// # Errors
///
/// Returns an error if the sound server cannot be asked or told.
pub fn cycle(backend: &dyn Backend, rules: &[Regex]) -> Result<Option<String>> {
    let sinks = backend.sinks()?;
    let candidates = select::candidates(&sinks, rules);
    let Some(next) = select::next_after(&candidates, &backend.default_sink()?) else {
        return Ok(None);
    };
    backend.set_default_sink(&next.name)?;
    Ok(Some(next.name.clone()))
}

/// Makes the default sink the first the first of `rules` to find one finds.
///
/// Returns its name, and the patterns before that one that found none.
///
/// # Errors
///
/// Returns an error if the sound server cannot be asked or told.
pub fn follow(backend: &dyn Backend, rules: &[Regex]) -> Result<(Option<String>, Vec<String>)> {
    let sinks = backend.sinks()?;
    let (found, unmatched) = select::first_match(&sinks, rules);
    let unmatched = unmatched.iter().map(ToString::to_string).collect();
    match found {
        Some(sink) => {
            backend.set_default_sink(&sink.name)?;
            Ok((Some(sink.name.clone()), unmatched))
        }
        None => Ok((None, unmatched)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::fake::Server;

    /// Returns `patterns` as rules.
    fn rules(patterns: &[&str]) -> Vec<Regex> {
        patterns
            .iter()
            .map(|pattern| {
                select::rule(pattern).expect("each test pattern is a regular expression")
            })
            .collect()
    }

    #[test]
    fn the_default_is_marked_in_the_list() {
        let server = Server::new(&["a", "b"], "b");
        assert_eq!(
            list(&server).expect("the fake sound server answers"),
            "  a\n* b\n"
        );
    }

    #[test]
    fn cycling_steps_through_the_sinks_the_rules_pick() {
        let server = Server::new(&["a", "b", "c"], "a");
        let picked = rules(&["c", "a"]);
        assert_eq!(
            cycle(&server, &picked)
                .expect("the fake sound server answers")
                .as_deref(),
            Some("c")
        );
        assert_eq!(
            cycle(&server, &picked)
                .expect("the fake sound server answers")
                .as_deref(),
            Some("a")
        );
        // With no rules, every sink.
        assert_eq!(
            cycle(&server, &[])
                .expect("the fake sound server answers")
                .as_deref(),
            Some("b")
        );
        assert_eq!(server.default_name(), "b");
        let empty = Server::new(&[], "");
        assert_eq!(cycle(&empty, &[]).expect("nothing to do"), None);
    }

    #[test]
    fn following_a_profile_sets_the_first_sink_a_rule_finds() {
        let server = Server::new(&["alsa_usb", "alsa_hdmi"], "alsa_usb");
        let (set, unmatched) =
            follow(&server, &rules(&["bluez", "alsa_h"])).expect("the fake sound server answers");
        assert_eq!(set.as_deref(), Some("alsa_hdmi"));
        assert_eq!(unmatched.len(), 1);
        assert_eq!(server.default_name(), "alsa_hdmi");
        let (none, _) = follow(&server, &rules(&["jack"])).expect("the fake sound server answers");
        assert_eq!(none, None);
        assert_eq!(server.default_name(), "alsa_hdmi", "left as it was");
    }
}
