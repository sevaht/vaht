//! Changes of the interface settings (02 §10.3), as edits of `settings.toml`.
//!
//! It also makes them to those a profile not in use is to carry.

use serde_json::Value;
use vaht_ipc::interface::{self, KEYS, SCOPED_TABLE};
use vaht_ipc::{ConfigEdit, ConfigPath, InterfaceSettings, Scope};

/// The tables of narrower scopes' interface settings, in a profile's.
const SCOPE_TABLES: [&str; 2] = ["outputs", "workspaces"];

/// Returns `settings` with `edits` made.
///
/// Each is of `settings.toml`, whose `interface` table is, in a profile's, the
/// scopes' tables beside the rest.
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
        let within = match path.parts() {
            [first, rest @ ..] if first == SCOPED_TABLE => rest,
            parts => parts,
        };
        match edit {
            // The whole `interface` table: every narrower scope's.
            ConfigEdit::Unset { .. } if within.is_empty() => {
                for table in SCOPE_TABLES {
                    changed.unset(&[table]);
                }
            }
            ConfigEdit::Set { value, .. } => changed.set(within, value.clone()),
            ConfigEdit::Unset { .. } => changed.unset(within),
        }
    }
    Ok(changed)
}

/// Returns the edits that put every interface setting back to its default.
///
/// That is for every output on every workspace, with no scope's own left.
#[must_use]
pub fn reset() -> Vec<ConfigEdit> {
    KEYS.iter()
        .chain(std::iter::once(&[SCOPED_TABLE].as_slice()))
        .filter_map(|key| ConfigPath::from_parts(key.iter().map(|&part| part.to_owned()).collect()))
        .map(|path| ConfigEdit::Unset { path })
        .collect()
}

/// Returns the edit that gives `scope` its own interface setting at `key`, or
/// takes it away.
///
/// It starts as `shown` (what it shows now); none takes it away.
#[must_use]
pub fn own(scope: &Scope, key: &[&str], shown: Option<Value>) -> Option<ConfigEdit> {
    let path = ConfigPath::from_parts(scope.interface_key(key))?;
    Some(match shown {
        Some(value) => ConfigEdit::Set { path, value },
        None => ConfigEdit::Unset { path },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Returns the path written as `text`.
    fn path(text: &str) -> ConfigPath {
        ConfigPath::parse(text).expect("the test's key is well-formed")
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

    #[test]
    fn a_scopes_own_setting_is_given_and_taken_away_and_reset_takes_every_scopes() {
        let dp2 = Scope::output("DP-2");
        let given = own(&dp2, &["taskbar", "edge"], Some(json!("top"))).expect("a key");
        assert_eq!(
            given,
            ConfigEdit::Set {
                path: path("interface.outputs.DP-2.taskbar.edge"),
                value: json!("top"),
            }
        );
        let changed = apply(&InterfaceSettings::default(), &[given]).expect("of the interface");
        assert_eq!(
            changed.to_value(),
            json!({ "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } }),
            "a profile's has the scopes' tables at its top"
        );
        let taken = own(&dp2, &["taskbar", "edge"], None).expect("a key");
        assert!(
            apply(&changed, &[taken])
                .expect("of the interface")
                .is_empty()
        );
        assert!(
            apply(&changed, &reset())
                .expect("of the interface")
                .is_empty()
        );
    }
}
