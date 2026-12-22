//! The settings an X program reads over XSETTINGS, as tests see them.
//!
//! [`decode`] reads the bytes of an `_XSETTINGS_SETTINGS` property by the
//! protocol's definition, independently of how vaht writes them.

use std::collections::BTreeMap;

/// One setting's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XSetting {
    /// A number.
    Integer(i32),
    /// A name.
    Text(String),
}

/// The protocol's alignment of every field, in bytes.
const ALIGNMENT: usize = 4;

/// The bytes after a header, read by position.
struct Reader<'bytes> {
    /// What has not been read.
    rest: &'bytes [u8],
    /// Whether numbers are written most significant byte first.
    is_big_endian: bool,
}

impl<'bytes> Reader<'bytes> {
    /// Takes the next `count` bytes.
    fn take(&mut self, count: usize) -> &'bytes [u8] {
        let (taken, rest) = self
            .rest
            .split_at_checked(count)
            .expect("the property is as long as it says");
        self.rest = rest;
        taken
    }

    /// Takes a 16-bit number.
    fn number16(&mut self) -> u16 {
        let bytes = self.take(2).try_into().expect("two bytes were taken");
        if self.is_big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }
    }

    /// Takes a 32-bit number.
    fn number32(&mut self) -> u32 {
        let bytes = self.take(4).try_into().expect("four bytes were taken");
        if self.is_big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    /// Takes `length` bytes of text and the padding after them.
    fn padded_text(&mut self, length: usize) -> String {
        let text = String::from_utf8_lossy(self.take(length)).into_owned();
        self.take((ALIGNMENT - length % ALIGNMENT) % ALIGNMENT);
        text
    }
}

/// Returns the settings in `property`, by name.
///
/// # Panics
///
/// Panics if `property` is not a well-formed table, of a type this knows.
#[must_use]
pub(crate) fn decode(property: &[u8]) -> BTreeMap<String, XSetting> {
    let mut reader = Reader {
        rest: property,
        is_big_endian: property.first() == Some(&1),
    };
    reader.take(ALIGNMENT);
    let _serial = reader.number32();
    let count = reader.number32();
    let mut settings = BTreeMap::new();
    for _ in 0..count {
        let type_number = reader.take(2)[0];
        let name_length = usize::from(reader.number16());
        let name = reader.padded_text(name_length);
        let _last_change = reader.number32();
        let value = match type_number {
            0 => XSetting::Integer(i32::from_ne_bytes(reader.number32().to_ne_bytes())),
            1 => {
                let length = usize::try_from(reader.number32()).expect("a length fits");
                XSetting::Text(reader.padded_text(length))
            }
            other => panic!("setting {name} has type {other}, which tests do not know"),
        };
        settings.insert(name, value);
    }
    assert!(reader.rest.is_empty(), "the table has nothing after it");
    settings
}
