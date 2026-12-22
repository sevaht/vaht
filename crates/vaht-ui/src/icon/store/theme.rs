//! The directories of an icon theme and what its `index.theme` says of them.

use std::collections::HashMap;
use std::path::PathBuf;

/// One directory of an icon theme, and the sizes it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ThemeDirectory {
    /// Where it is.
    pub(super) path: PathBuf,
    /// The size its pictures are drawn for.
    pub(super) size: u32,
    /// The sizes a scalable directory's pictures may be drawn at, if it is
    /// one.
    ///
    /// It is none for a directory of pictures of one size.
    pub(super) scalable_range: Option<(u32, u32)>,
}

impl ThemeDirectory {
    /// Returns how well the directory suits `size`, best first.
    ///
    /// A picture exactly that size, then a scalable one, then the closest
    /// bigger picture, then the closest smaller.
    pub(super) fn rank(&self, size: u32) -> (u8, u32) {
        if self.scalable_range.is_some() {
            return (1, 0);
        }
        match self.size.cmp(&size) {
            std::cmp::Ordering::Equal => (0, 0),
            std::cmp::Ordering::Greater => (2, self.size - size),
            std::cmp::Ordering::Less => (3, size - self.size),
        }
    }
}

/// What a theme's `index.theme` says.
#[derive(Debug, Default)]
pub(super) struct ThemeIndex {
    /// The themes it inherits, in order.
    pub(super) inherits: Vec<String>,
    /// Its directories: the path in the theme, and the size.
    ///
    /// A scalable one also has the sizes it may be drawn at. Directories drawn
    /// for a higher resolution screen (`Scale` above 1) are left out.
    pub(super) directories: Vec<IndexedDirectory>,
}

/// A directory an `index.theme` lists.
#[derive(Debug)]
pub(super) struct IndexedDirectory {
    /// Its path in the theme.
    pub(super) relative: String,
    /// The size its pictures are drawn for.
    pub(super) size: u32,
    /// For a scalable one, the sizes it may be drawn at.
    pub(super) scalable_range: Option<(u32, u32)>,
}

impl ThemeIndex {
    /// Reads `text`, an `index.theme`.
    pub(super) fn parse(text: &str) -> Self {
        let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                sections.push((name.to_owned(), HashMap::new()));
            } else if let Some((key, value)) = line.split_once('=')
                && let Some((_, keys)) = sections.last_mut()
            {
                keys.insert(key.trim().to_owned(), value.trim().to_owned());
            }
        }
        let list = |text: Option<&String>| -> Vec<String> {
            text.map(|text| {
                text.split(',')
                    .map(|part| part.trim().to_owned())
                    .filter(|part| !part.is_empty())
                    .collect()
            })
            .unwrap_or_default()
        };
        let mut index = Self::default();
        let Some((_, theme)) = sections.iter().find(|(name, _)| name == "Icon Theme") else {
            return index;
        };
        index.inherits = list(theme.get("Inherits"));
        for relative in list(theme.get("Directories")) {
            let Some((_, keys)) = sections.iter().find(|(name, _)| *name == relative) else {
                continue;
            };
            let number = |key: &str| keys.get(key).and_then(|value| value.parse::<u32>().ok());
            if number("Scale").is_some_and(|scale| scale > 1) {
                continue;
            }
            let Some(size) = number("Size") else {
                continue;
            };
            let scalable_range =
                (keys.get("Type").map(String::as_str) == Some("Scalable")).then(|| {
                    (
                        number("MinSize").unwrap_or(size),
                        number("MaxSize").unwrap_or(size),
                    )
                });
            index.directories.push(IndexedDirectory {
                relative,
                size,
                scalable_range,
            });
        }
        index
    }
}
