//! Reading a TOML table into a map whose keys are parsed values.
//!
//! Two keys that parse to the same value are refused.
//!
//! One entry's text may name several keys, separated by `|`, which share its
//! value (`XF86AudioPlay | Super+P`). Binding keys are written in several
//! equivalent ways (`Super+T`, `Mod4+t`). A plain map would keep whichever came
//! last and silently drop the other; [`deserialize`] reports the duplicate
//! instead.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

use serde::de::value::StrDeserializer;
use serde::de::{self, Deserializer, IntoDeserializer, MapAccess, Visitor};

/// The keys one entry's text names.
struct Alternatives<Key>(Vec<Key>);

impl<Key> Alternatives<Key> {
    /// What separates them.
    const SEPARATOR: char = '|';
}

impl<'de, Key: serde::Deserialize<'de>> serde::Deserialize<'de> for Alternatives<Key> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let parts: Vec<&str> = text.split(Self::SEPARATOR).collect();
        // A text without alternatives is its key's to read, spaces and all.
        let parts = if parts.len() > 1 {
            parts.into_iter().map(str::trim).collect()
        } else {
            parts
        };
        if parts.len() > 1 && parts.contains(&"") {
            return Err(de::Error::custom(format!(
                "`{text}` has nothing on one side of a `{}`",
                Self::SEPARATOR
            )));
        }
        parts
            .into_iter()
            .map(|part| {
                let part: StrDeserializer<'_, D::Error> = part.into_deserializer();
                Key::deserialize(part)
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

/// Reads a table into a map, refusing two keys that mean the same.
///
/// Each of an entry's alternative keys gets its value; `Super+T` and `Mod4+t`
/// mean the same.
pub(crate) fn deserialize<'de, D, Key, Value>(
    deserializer: D,
) -> Result<HashMap<Key, Value>, D::Error>
where
    D: Deserializer<'de>,
    Key: serde::Deserialize<'de> + Eq + Hash + fmt::Display,
    Value: serde::Deserialize<'de> + Clone,
{
    /// Reads the map.
    struct UniqueMap<Key, Value>(PhantomData<(Key, Value)>);

    impl<'de, Key, Value> Visitor<'de> for UniqueMap<Key, Value>
    where
        Key: serde::Deserialize<'de> + Eq + Hash + fmt::Display,
        Value: serde::Deserialize<'de> + Clone,
    {
        type Value = HashMap<Key, Value>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a table of bindings")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut bindings = HashMap::new();
            while let Some((keys, value)) = map.next_entry::<Alternatives<Key>, Value>()? {
                for key in keys.0 {
                    match bindings.entry(key) {
                        Entry::Occupied(occupied) => {
                            return Err(de::Error::custom(format!(
                                "`{}` is bound twice",
                                occupied.key()
                            )));
                        }
                        Entry::Vacant(vacant) => {
                            vacant.insert(value.clone());
                        }
                    }
                }
            }
            Ok(bindings)
        }
    }

    deserializer.deserialize_map(UniqueMap(PhantomData))
}
