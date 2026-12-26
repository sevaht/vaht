//! Key bindings: chains of chords and what they run (02 §6).
//!
//! A binding's key is one chord (`Super+T`) or a chain of them separated
//! by spaces (`Super+A Super+B`, Fluxbox's chained bindings): the chain
//! runs its command once every chord of it is pressed in turn. A chain's
//! beginning cannot be bound itself, as nothing would tell the two apart,
//! and one chord cannot be bound both with `AnyModifiers` and without.

use std::collections::HashMap;
use std::fmt;

use serde::de::{self, Deserializer};

use super::super::command::Command;
use super::super::unique_map;
use super::matching::Match;
use super::{Ambiguity, ChordPattern, KeyChord, ModifierRule};

/// Chords pressed one after another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct KeyChain(pub(super) Vec<ChordPattern>);

impl KeyChain {
    /// Parses `Super+A Super+B`.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let chords = text
            .split_whitespace()
            .map(ChordPattern::parse)
            .collect::<Result<Vec<_>, _>>()?;
        if chords.is_empty() {
            return Err("a key binding needs a key".to_owned());
        }
        Ok(Self(chords))
    }
}

impl fmt::Display for KeyChain {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chords = self.0.iter();
        if let Some(first) = chords.next() {
            first.fmt(formatter)?;
        }
        for chord in chords {
            write!(formatter, " {chord}")?;
        }
        Ok(())
    }
}

impl<'de> serde::Deserialize<'de> for KeyChain {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// What the chords pressed so far are bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyLookup<'table> {
    /// A whole binding: this runs.
    Bound(&'table Command),
    /// The beginning of a chain, its last chord matched by this: more
    /// chords are to come.
    Chain(ChordPattern),
    /// Nothing runs, but the chord is taken: bindings tie for it.
    Ambiguous(Ambiguity),
    /// Nothing.
    Unbound,
}

/// The key bindings of `[keys]` or of a key mode.
#[derive(Debug, Clone, Default)]
pub(crate) struct KeyTable {
    /// Each binding.
    bindings: HashMap<KeyChain, Command>,
    /// The chords that go on from each beginning of the chains bound, the
    /// empty one among them.
    followers: HashMap<Vec<ChordPattern>, Vec<ChordPattern>>,
}

impl KeyTable {
    /// Returns what `chord` is bound to after the chords of a chain that
    /// `before` matched.
    pub(crate) fn lookup(&self, before: &[ChordPattern], chord: KeyChord) -> KeyLookup<'_> {
        let candidates = self
            .followers
            .get(before)
            .into_iter()
            .flatten()
            .filter(|pattern| pattern.key == chord.key)
            .map(|pattern| (pattern.rule, *pattern));
        let chain = |last| KeyChain([before, &[last]].concat());
        match ModifierRule::pick(candidates, chord.modifiers) {
            Match::Unbound => KeyLookup::Unbound,
            Match::Ambiguous(tied) => {
                let pressed: Vec<String> = before
                    .iter()
                    .map(|pattern| pattern.chord())
                    .chain([chord])
                    .map(|chord| chord.to_string())
                    .collect();
                KeyLookup::Ambiguous(Ambiguity::new(
                    &pressed.join(" "),
                    tied.into_iter().map(chain),
                ))
            }
            Match::Bound(pattern) => self
                .bindings
                .get(&chain(pattern))
                .map_or(KeyLookup::Chain(pattern), KeyLookup::Bound),
        }
    }

    /// Returns whether `chain` is bound.
    pub(crate) fn binds(&self, chain: &KeyChain) -> bool {
        self.bindings.contains_key(chain)
    }

    /// Returns every binding, with the chords it is pressed with.
    pub(crate) fn bindings(&self) -> impl Iterator<Item = (&KeyChain, &Command)> {
        self.bindings.iter()
    }

    /// Returns every command bound.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &Command> {
        self.bindings.values()
    }

    /// Builds the table of `bindings`, refusing bindings that cannot all be
    /// meant.
    ///
    /// That is a chain whose beginning is bound too, a chain that repeats, or a
    /// chord bound both with `AnyModifiers` and without.
    fn new(bindings: HashMap<KeyChain, Command>) -> Result<Self, String> {
        let mut followers = HashMap::<Vec<ChordPattern>, Vec<ChordPattern>>::new();
        for (chain, command) in &bindings {
            if chain.0.len() > 1 && command.repeats() {
                return Err(format!("`{chain}`: a chain of keys cannot repeat"));
            }
            for (length, &next) in chain.0.iter().enumerate() {
                let beginning = &chain.0[..length];
                if length > 0 && bindings.contains_key(&KeyChain(beginning.to_vec())) {
                    return Err(format!(
                        "`{}` is bound, so it cannot begin `{chain}`",
                        KeyChain(beginning.to_vec())
                    ));
                }
                let known = followers.entry(beginning.to_vec()).or_default();
                if known.contains(&next) {
                    continue;
                }
                if known.iter().any(|other| other.chord() == next.chord()) {
                    return Err(format!(
                        "`{}` is bound both with {} and without",
                        next.chord(),
                        ModifierRule::ANY_WORD
                    ));
                }
                known.push(next);
            }
        }
        Ok(Self {
            bindings,
            followers,
        })
    }
}

impl schemars::JsonSchema for KeyTable {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "KeyTable".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Key chords, or chains of them separated by spaces, and what each does.",
            "additionalProperties": generator.subschema_for::<Command>(),
        })
    }
}

impl<'de> serde::Deserialize<'de> for KeyTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bindings = unique_map::deserialize(deserializer)?;
        Self::new(bindings).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use smithay::input::keyboard::Keysym;

    use super::super::Modifiers;
    use super::*;
    use crate::config::command::Action;

    /// Parses a table.
    fn table(text: &str) -> Result<KeyTable, String> {
        toml::from_str(text).map_err(|error| error.message().to_owned())
    }

    /// `key` pressed with Super held.
    fn with_super(key: Keysym) -> KeyChord {
        KeyChord::new(
            Modifiers::named("Super").expect("the test names a known modifier"),
            key,
        )
    }

    /// Returns what `chords`, pressed in turn, are bound to.
    fn pressed<'table>(table: &'table KeyTable, chords: &[KeyChord]) -> KeyLookup<'table> {
        let mut before = Vec::new();
        let mut found = KeyLookup::Unbound;
        for &chord in chords {
            found = table.lookup(&before, chord);
            if let KeyLookup::Chain(pattern) = found {
                before.push(pattern);
            }
        }
        found
    }

    /// `key` pressed with the modifiers `names` held.
    fn with(names: &[&str], key: Keysym) -> KeyChord {
        let mut held = Modifiers::default();
        for name in names {
            held.insert(Modifiers::named(name).expect("the test names a known modifier"));
        }
        KeyChord::new(held, key)
    }

    /// The command `text`.
    fn runs(text: &str) -> Command {
        Command::Run(Action::parse(text).expect("the test's input is well-formed"))
    }

    #[test]
    fn a_chain_runs_once_every_chord_is_pressed() {
        let parsed = table("\"Super+X Super+T\" = \"exec kitty\"\n\"Super+R\" = \"reload\"")
            .expect("the test's input is well-formed");
        let x = with_super(Keysym::x);
        assert!(matches!(pressed(&parsed, &[x]), KeyLookup::Chain(_)));
        assert_eq!(
            pressed(&parsed, &[x, with_super(Keysym::t)]),
            KeyLookup::Bound(&runs("exec kitty"))
        );
        assert_eq!(
            pressed(&parsed, &[x, with_super(Keysym::r)]),
            KeyLookup::Unbound,
            "a binding of its own is not part of the chain"
        );
        assert_eq!(
            pressed(&parsed, &[with_super(Keysym::r)]),
            KeyLookup::Bound(&runs("reload"))
        );
        assert_eq!(
            pressed(&parsed, &[with(&[], Keysym::x)]),
            KeyLookup::Unbound
        );
    }

    #[rstest]
    #[case::nothing_held(&[], "exec loose")]
    #[case::the_exact_one(&["Shift"], "exec exact")]
    #[case::another(&["Ctrl"], "exec loose")]
    #[case::the_exact_one_and_more(&["Shift", "Ctrl"], "exec loose")]
    #[case::the_more_specific(&["Super"], "exec super")]
    fn a_marked_binding_takes_what_no_exact_one_does(
        #[case] held: &[&str],
        #[case] expected: &str,
    ) {
        let parsed = table(
            "\"AnyModifiers+X\" = \"exec loose\"\n\"Shift+X\" = \"exec exact\"\n\
             \"AnyModifiers+Super+X\" = \"exec super\"\n",
        )
        .expect("the test's input is well-formed");
        assert_eq!(
            pressed(&parsed, &[with(held, Keysym::x)]),
            KeyLookup::Bound(&runs(expected))
        );
    }

    #[test]
    fn two_marked_bindings_naming_as_many_modifiers_tie() {
        let parsed =
            table("\"AnyModifiers+Shift+X\" = \"reload\"\n\"anymodifiers+Ctrl+X\" = \"exit\"\n")
                .expect("the test's input is well-formed");
        assert_eq!(
            pressed(&parsed, &[with(&["Ctrl", "Shift"], Keysym::x)]),
            KeyLookup::Ambiguous(Ambiguity {
                pressed: "Ctrl+Shift+x".to_owned(),
                bindings: vec![
                    "AnyModifiers+Ctrl+x".to_owned(),
                    "AnyModifiers+Shift+x".to_owned()
                ],
            })
        );
        assert_eq!(
            pressed(&parsed, &[with(&[], Keysym::x)]),
            KeyLookup::Unbound
        );
    }

    #[test]
    fn a_chains_chords_are_each_matched_alike() {
        let parsed = table("\"AnyModifiers+Super+X AnyModifiers+T\" = \"exit\"")
            .expect("the test's input is well-formed");
        let chords = [
            with(&["Super", "Shift"], Keysym::x),
            with(&["Ctrl"], Keysym::t),
        ];
        assert_eq!(pressed(&parsed, &chords), KeyLookup::Bound(&runs("exit")));
    }

    #[rstest]
    #[case::one_chord("\"X\" = \"exit\"\n\"AnyModifiers+X\" = \"reload\"")]
    #[case::a_chains_beginning("\"X T\" = \"exit\"\n\"AnyModifiers+X R\" = \"reload\"")]
    fn a_chord_marked_and_not_is_refused(#[case] text: &str) {
        let error = table(text).expect_err("both ways");
        assert!(error.contains("with AnyModifiers and without"), "{error}");
    }

    #[test]
    fn a_chain_writes_what_it_reads() {
        let chain = KeyChain::parse("Super+x  t").expect("the test's input is well-formed");
        assert_eq!(chain.to_string(), "Super+x t");
    }

    #[test]
    fn a_bound_beginning_or_repeating_chain_is_refused() {
        let error =
            table("\"Super+X\" = \"reload\"\n\"Super+X T\" = \"exit\"").expect_err("ambiguous");
        assert!(error.contains("cannot begin"), "{error}");
        let error = table("\"Super+X T\" = { repeat = \"exit\" }").expect_err("a repeating chain");
        assert!(error.contains("cannot repeat"), "{error}");
        assert!(table("\"\" = \"exit\"").is_err());
    }
}
