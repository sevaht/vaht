//! Which sink: the ones a profile prefers, the next one to cycle to, and the
//! first the profile's rules find. Pure, so tests follow it alone.

use regex::Regex;

use crate::backend::Sink;

/// Returns the rule `pattern` as a regular expression anchored at a sink name's
/// start.
///
/// It matches as Python's `re.match` does, which `av-output-switcher`'s
/// profiles were written for.
///
/// # Errors
///
/// Returns an error if `pattern` is not a regular expression.
pub fn rule(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&format!("^(?:{pattern})"))
}

/// Returns every sink of `sinks` that `pattern` matches, in the server's
/// order.
///
/// The first is the one a profile gets.
///
/// # Errors
///
/// Returns an error if `pattern` is not a regular expression.
pub fn matching<'sinks>(
    sinks: &'sinks [Sink],
    pattern: &str,
) -> Result<Vec<&'sinks Sink>, regex::Error> {
    let rule = rule(pattern)?;
    Ok(sinks
        .iter()
        .filter(|sink| rule.is_match(&sink.name))
        .collect())
}

/// Returns the sinks to cycle through.
///
/// For each of `rules`, in order, it is the first sink of `sinks` it matches
/// that no earlier rule took; and every sink if there are no rules, or none
/// matches.
#[must_use]
pub fn candidates<'sinks>(sinks: &'sinks [Sink], rules: &[Regex]) -> Vec<&'sinks Sink> {
    let mut remaining: Vec<&Sink> = sinks.iter().collect();
    let mut chosen = Vec::new();
    for rule in rules {
        if let Some(index) = remaining.iter().position(|sink| rule.is_match(&sink.name)) {
            chosen.push(remaining.remove(index));
        }
    }
    if chosen.is_empty() {
        sinks.iter().collect()
    } else {
        chosen
    }
}

/// Returns the sink after the one called `current` among `candidates`, wrapping
/// round.
///
/// The first if `current` is not one of them; none if there are none.
#[must_use]
pub fn next_after<'sinks>(candidates: &[&'sinks Sink], current: &str) -> Option<&'sinks Sink> {
    let after = candidates
        .iter()
        .position(|sink| sink.name == current)
        .map_or(0, |index| index + 1);
    candidates.get(after % candidates.len().max(1)).copied()
}

/// Returns the first sink that the first matching rule of `rules` picks.
///
/// It also returns the rules before that one, which matched no sink.
#[must_use]
pub fn first_match<'sinks, 'rules>(
    sinks: &'sinks [Sink],
    rules: &'rules [Regex],
) -> (Option<&'sinks Sink>, Vec<&'rules Regex>) {
    let mut unmatched = Vec::new();
    for rule in rules {
        if let Some(sink) = sinks.iter().find(|sink| rule.is_match(&sink.name)) {
            return (Some(sink), unmatched);
        }
        unmatched.push(rule);
    }
    (None, unmatched)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sinks(names: &[&str]) -> Vec<Sink> {
        names
            .iter()
            .map(|name| Sink {
                name: (*name).to_owned(),
                description: String::new(),
            })
            .collect()
    }

    fn rules(patterns: &[&str]) -> Vec<Regex> {
        patterns
            .iter()
            .map(|pattern| rule(pattern).expect("valid"))
            .collect()
    }

    fn names<'a>(sinks: &[&'a Sink]) -> Vec<&'a str> {
        sinks.iter().map(|sink| sink.name.as_str()).collect()
    }

    const ALL: [&str; 3] = [
        "alsa_output.usb-Yeti.analog-stereo",
        "alsa_output.pci-0000_06.analog-stereo",
        "alsa_output.pci-0000_01.hdmi-stereo",
    ];

    #[test]
    fn a_rule_matches_at_the_start_of_a_name_only() {
        let rule = rule(r"alsa_output\.pci-.*\.analog-stereo").expect("valid");
        assert!(rule.is_match("alsa_output.pci-0000_06.analog-stereo"));
        assert!(!rule.is_match("x.alsa_output.pci-0000_06.analog-stereo"));
    }

    #[test]
    fn every_sink_a_pattern_matches_is_listed_in_the_servers_order() {
        let all = sinks(&ALL);
        let found = matching(&all, "alsa_output.pci").expect("a pattern");
        assert_eq!(names(&found), [ALL[1], ALL[2]]);
        assert_eq!(names(&matching(&all, "bluez").expect("a pattern")), [""; 0]);
        assert!(matching(&all, "(").is_err());
    }

    #[test]
    fn candidates_are_what_the_rules_pick_in_their_order_and_all_without_any() {
        let all = sinks(&ALL);
        let picked = candidates(
            &all,
            &rules(&[r"alsa_output\.pci-.*\.hdmi", r"alsa_output\.usb-"]),
        );
        assert_eq!(
            names(&picked),
            [
                "alsa_output.pci-0000_01.hdmi-stereo",
                "alsa_output.usb-Yeti.analog-stereo"
            ]
        );
        assert_eq!(names(&candidates(&all, &[])), ALL);
        assert_eq!(
            names(&candidates(&all, &rules(&["nothing"]))),
            ALL,
            "no rule matching falls back to every sink"
        );
        // Two rules do not pick one sink twice.
        let twice = candidates(&all, &rules(&["alsa_output.pci", "alsa_output.pci"]));
        assert_eq!(
            names(&twice),
            [
                "alsa_output.pci-0000_06.analog-stereo",
                "alsa_output.pci-0000_01.hdmi-stereo"
            ]
        );
    }

    #[test]
    fn the_next_sink_follows_the_current_one_and_wraps() {
        let all = sinks(&ALL);
        let every: Vec<&Sink> = all.iter().collect();
        let next = |current: &str| next_after(&every, current).map(|sink| sink.name.as_str());
        assert_eq!(next(ALL[0]), Some(ALL[1]));
        assert_eq!(next(ALL[2]), Some(ALL[0]), "wrapping round");
        assert_eq!(
            next("not-a-candidate"),
            Some(ALL[0]),
            "from outside, the first"
        );
        assert_eq!(next_after(&[], "x"), None);
    }

    #[test]
    fn the_first_rule_that_finds_a_sink_decides_and_the_ones_before_it_are_reported() {
        let all = sinks(&ALL);
        let rules = rules(&["bluez", r"alsa_output\.pci-.*hdmi", "alsa_output"]);
        let (found, unmatched) = first_match(&all, &rules);
        assert_eq!(found.map(|sink| sink.name.as_str()), Some(ALL[2]));
        assert_eq!(unmatched.len(), 1);
        let missing = self::rules(&["bluez", "jack"]);
        let (none, unmatched) = first_match(&all, &missing);
        assert_eq!(none, None);
        assert_eq!(unmatched.len(), 2);
    }
}
