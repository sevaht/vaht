//! Changes of the interface settings (02 §10.3), as edits of
//! `settings.toml`, and making them to those a profile not in use is to
//! carry.

use vaht_ipc::interface::{self, KEYS};
use vaht_ipc::{ConfigEdit, ConfigPath, InterfaceSettings};

/// Returns `settings` with `edits` made.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of an interface setting.
pub fn apply(
    settings: &InterfaceSettings,
    edits: &[ConfigEdit],
) -> Result<InterfaceSettings, String> {
    let mut changed = settings.clone();
    for edit in edits {
        let path = match edit {
            ConfigEdit::Set { path, .. } | ConfigEdit::Unset { path } => path,
        };
        if !interface::is_interface(path.parts()) {
            return Err(format!("{path} is not an interface setting"));
        }
        match edit {
            ConfigEdit::Set { path, value } => changed.set(path.parts(), value.clone()),
            ConfigEdit::Unset { path } => changed.unset(path.parts()),
        }
    }
    Ok(changed)
}

/// Returns the edits that put every interface setting back to its default.
#[must_use]
pub fn reset() -> Vec<ConfigEdit> {
    KEYS.iter()
        .filter_map(|key| ConfigPath::from_parts(key.iter().map(|&part| part.to_owned()).collect()))
        .map(|path| ConfigEdit::Unset { path })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Returns the path written as `text`.
    fn path(text: &str) -> ConfigPath {
        ConfigPath::parse(text).expect("a path")
    }

    #[test]
    fn edits_of_interface_settings_are_made_and_others_refused() {
        let start = InterfaceSettings::of(&json!({ "taskbar": { "edge": "top" } }));
        let changed = apply(
            &start,
            &[
                ConfigEdit::Set {
                    path: path("blur.enabled"),
                    value: json!(false),
                },
                ConfigEdit::Unset {
                    path: path("taskbar.edge"),
                },
            ],
        )
        .expect("interface settings");
        assert_eq!(changed.to_value(), json!({ "blur": { "enabled": false } }));
        let refused = apply(
            &start,
            &[ConfigEdit::Unset {
                path: path("focus.model"),
            }],
        );
        assert!(refused.is_err());
        let reset = apply(&changed, &reset()).expect("interface settings");
        assert!(reset.is_empty(), "{reset:?}");
    }
}
