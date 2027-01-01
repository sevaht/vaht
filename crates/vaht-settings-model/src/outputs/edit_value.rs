//! Edits of `settings.toml` made to a part of it held as a value.
//!
//! The window makes them to the wallpapers or look a profile not in use is to
//! carry.

use serde::Serialize;
use serde::de::DeserializeOwned;
use vaht_ipc::ConfigEdit;

/// Returns `part`, the table of `settings.toml` at `key`, with `edits` made.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of the part or leaves it
/// unreadable.
pub(super) fn apply_at<T: Serialize + DeserializeOwned>(
    part: &T,
    edits: &[ConfigEdit],
    key: &str,
) -> Result<T, String> {
    apply(part, edits, |parts| {
        parts
            .split_first()
            .and_then(|(first, within)| (first == key).then_some(within))
    })
}

/// Returns `part` with `edits` made, each edit's path made the path within
/// `part` by `within` (none: not of the part).
///
/// # Errors
///
/// Returns what is wrong if an edit is not of the part or leaves it
/// unreadable.
pub(super) fn apply<T: Serialize + DeserializeOwned>(
    part: &T,
    edits: &[ConfigEdit],
    within: impl Fn(&[String]) -> Option<&[String]>,
) -> Result<T, String> {
    let mut value = serde_json::to_value(part).map_err(|error| error.to_string())?;
    for edit in edits {
        let (path, written) = match edit {
            ConfigEdit::Set { path, value } => (path, Some(value)),
            ConfigEdit::Unset { path } => (path, None),
        };
        let Some(inner) = within(path.parts()) else {
            return Err(format!("{path} is not a setting of this part"));
        };
        set(&mut value, inner, written.cloned())?;
    }
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Sets the value at `path` within `value` to `written`, or takes it away.
///
/// It makes the tables on the way that are not there.
fn set(
    value: &mut serde_json::Value,
    path: &[String],
    written: Option<serde_json::Value>,
) -> Result<(), String> {
    let Some((last, tables)) = path.split_last() else {
        *value = written.unwrap_or_else(|| serde_json::json!({}));
        return Ok(());
    };
    let mut table = value;
    for part in tables {
        let Some(object) = table.as_object_mut() else {
            return Err(format!("{part} is not in a table"));
        };
        table = object
            .entry(part.clone())
            .or_insert_with(|| serde_json::json!({}));
    }
    let Some(object) = table.as_object_mut() else {
        return Err(format!("{last} is not in a table"));
    };
    match written {
        Some(written) => {
            object.insert(last.clone(), written);
        }
        None => {
            object.remove(last);
        }
    }
    Ok(())
}
