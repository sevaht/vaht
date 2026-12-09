//! What changing a wallpaper writes: the edits of `settings.toml` for each
//! change the window offers, which are also made to wallpapers a profile not
//! in use is to carry ([`apply`]).
//!
//! A wallpaper of a [`Scope`] is the table at [`Scope::wallpaper_key`]: every
//! output's is `[wallpaper]` itself. Each is complete, so giving one of its own
//! to a scope copies the wallpaper it shows now, and taking it away puts the
//! scope back to what it would show without.

use vaht_ipc::{
    Background, ConfigEdit, ConfigPath, Scope, WallpaperChoice, WallpaperFit, Wallpapers,
};

/// A change to a wallpaper's settings, which the person made.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// The background is this.
    Background(Background),
    /// The image is at this path (as written); none for no image.
    Image(Option<String>),
    /// The image fills the output this way.
    Fit(WallpaperFit),
}

/// Returns the path of the setting `rest` within the wallpaper of `scope`.
fn path(scope: &Scope, rest: &[&str]) -> ConfigPath {
    ConfigPath::from_parts(scope.wallpaper_key(rest)).expect("a wallpaper's settings have keys")
}

/// Returns the value a setting is written as: the wallpaper's part, as JSON.
fn written(value: Result<serde_json::Value, serde_json::Error>) -> serde_json::Value {
    value.expect("a wallpaper is made of strings")
}

/// Returns the edit that makes `change` to the wallpaper of `scope`, which
/// has a table of its own.
#[must_use]
pub fn edit(scope: &Scope, change: &Change) -> ConfigEdit {
    match change {
        Change::Background(background) => ConfigEdit::Set {
            path: path(scope, &["background"]),
            value: written(serde_json::to_value(background)),
        },
        Change::Image(Some(image)) => ConfigEdit::Set {
            path: path(scope, &["image"]),
            value: serde_json::Value::String(image.clone()),
        },
        Change::Image(None) => ConfigEdit::Unset {
            path: path(scope, &["image"]),
        },
        Change::Fit(fit) => ConfigEdit::Set {
            path: path(scope, &["fit"]),
            value: written(serde_json::to_value(fit)),
        },
    }
}

/// The key the wallpapers are under in `settings.toml`, which every edit's
/// path starts with.
const KEY: &str = "wallpaper";

/// Returns `wallpapers` with `edits` made, as `settings.toml` would have them.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of the wallpapers or leaves them
/// unreadable.
pub fn apply(wallpapers: &Wallpapers, edits: &[ConfigEdit]) -> Result<Wallpapers, String> {
    let mut value = serde_json::to_value(wallpapers).map_err(|error| error.to_string())?;
    for edit in edits {
        let (path, written) = match edit {
            ConfigEdit::Set { path, value } => (path, Some(value)),
            ConfigEdit::Unset { path } => (path, None),
        };
        let Some((first, inner)) = path.parts().split_first() else {
            return Err("an edit needs a key".to_owned());
        };
        if first != KEY {
            return Err(format!("{path} is not a wallpaper's setting"));
        }
        set(&mut value, inner, written.cloned())?;
    }
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Sets the value at `path` within `value` to `written`, or takes it away,
/// making the tables on the way that are not there.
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

/// Returns whether the output `scope` names has wallpapers for workspaces,
/// which a table of its own keeps beside its usual wallpaper.
fn keeps_workspaces(scope: &Scope, wallpapers: &Wallpapers) -> bool {
    scope.workspace.is_none()
        && scope
            .output
            .as_ref()
            .and_then(|connector| wallpapers.outputs.get(connector))
            .is_some_and(|own| !own.workspaces.is_empty())
}

/// Returns the edits that give `scope` a wallpaper of its own, a copy of
/// `shown`.
#[must_use]
pub fn give(scope: &Scope, shown: &WallpaperChoice, wallpapers: &Wallpapers) -> Vec<ConfigEdit> {
    if !keeps_workspaces(scope, wallpapers) {
        return vec![ConfigEdit::Set {
            path: path(scope, &[]),
            value: written(serde_json::to_value(shown)),
        }];
    }
    // The workspaces' wallpapers are in the table: only the usual one is
    // written, a key at a time.
    let mut edits = vec![
        edit(scope, &Change::Background(shown.background)),
        edit(scope, &Change::Fit(shown.fit)),
    ];
    if shown.image.is_some() {
        edits.push(edit(scope, &Change::Image(shown.image.clone())));
    }
    edits
}

/// Returns the edits that take away the wallpaper of its own `scope` has.
#[must_use]
pub fn take_away(scope: &Scope, wallpapers: &Wallpapers) -> Vec<ConfigEdit> {
    let unset = |rest: &[&str]| ConfigEdit::Unset {
        path: path(scope, rest),
    };
    if keeps_workspaces(scope, wallpapers) {
        vec![unset(&["background"]), unset(&["image"]), unset(&["fit"])]
    } else {
        vec![unset(&[])]
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use serde_json::json;
    use vaht_ipc::{Color, WorkspaceNumber};

    use super::*;

    /// Returns workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("from 1"))
    }

    /// Returns the wallpapers `text` says.
    fn wallpapers(text: &str) -> Wallpapers {
        serde_json::from_str(text).expect("valid")
    }

    /// Returns the path written as `text`.
    fn key(text: &str) -> ConfigPath {
        ConfigPath::parse(text).expect("a key")
    }

    #[test]
    fn a_change_is_written_where_its_scope_keeps_its_wallpaper() {
        let scope = Scope {
            output: Some("DP-2".to_owned()),
            workspace: Some(workspace(3)),
        };
        assert_eq!(
            edit(&scope, &Change::Image(Some("~/a.png".to_owned()))),
            ConfigEdit::Set {
                path: key("wallpaper.outputs.DP-2.workspaces.3.image"),
                value: json!("~/a.png"),
            }
        );
        assert_eq!(
            edit(&Scope::default(), &Change::Image(None)),
            ConfigEdit::Unset {
                path: key("wallpaper.image"),
            }
        );
        assert_eq!(
            edit(
                &Scope::default(),
                &Change::Background(Background::Solid(Color::rgb(1, 2, 3)))
            ),
            ConfigEdit::Set {
                path: key("wallpaper.background"),
                value: json!({ "solid": "#010203" }),
            }
        );
        assert_eq!(
            edit(&Scope::default(), &Change::Fit(WallpaperFit::Tile)),
            ConfigEdit::Set {
                path: key("wallpaper.fit"),
                value: json!("tile"),
            }
        );
    }

    #[test]
    fn a_scope_is_given_a_table_copying_what_it_shows_and_loses_it_whole() {
        let every = wallpapers(r#"{ "image": "sky.png", "fit": "tile" }"#);
        let (_, shown) = every.shown_on("DP-2", Some(workspace(2)));
        let scope = Scope {
            output: None,
            workspace: Some(workspace(2)),
        };
        assert_eq!(
            give(&scope, &shown, &every),
            [ConfigEdit::Set {
                path: key("wallpaper.workspaces.2"),
                value: json!({
                    "background": { "solid": "#1a1a1a" },
                    "image": "sky.png",
                    "fit": "tile",
                }),
            }]
        );
        assert_eq!(
            take_away(&scope, &every),
            [ConfigEdit::Unset {
                path: key("wallpaper.workspaces.2"),
            }]
        );
    }

    #[test]
    fn an_outputs_usual_wallpaper_is_changed_without_losing_its_workspaces() {
        let own = wallpapers(
            r#"{ "outputs": { "DP-2": { "workspaces": { "2": { "image": "two.png" } } } } }"#,
        );
        let scope = Scope::output("DP-2");
        let (_, shown) = own.shown_on("DP-2", None);
        let given = give(&scope, &shown, &own);
        assert_eq!(
            given.len(),
            2,
            "a background and a fit, no image: {given:?}"
        );
        assert_eq!(
            given[0],
            ConfigEdit::Set {
                path: key("wallpaper.outputs.DP-2.background"),
                value: json!({ "solid": "#1a1a1a" }),
            }
        );
        assert_eq!(
            take_away(&scope, &own),
            ["background", "image", "fit"].map(|setting| ConfigEdit::Unset {
                path: key(&format!("wallpaper.outputs.DP-2.{setting}")),
            })
        );
    }

    #[test]
    fn edits_made_to_wallpapers_give_what_the_file_would_say() {
        let every = wallpapers(r#"{ "image": "sky.png" }"#);
        let scope = Scope::output("DP-2");
        let (_, shown) = every.shown_on("DP-2", None);
        let mut edits = give(&scope, &shown, &every);
        edits.push(edit(&scope, &Change::Image(Some("tv.png".to_owned()))));
        let given = apply(&every, &edits).expect("applies");
        assert_eq!(
            given,
            wallpapers(
                r##"{ "image": "sky.png", "outputs": { "DP-2": {
                    "background": { "solid": "#1a1a1a" }, "image": "tv.png", "fit": "fill"
                } } }"##
            )
        );
        assert_eq!(
            apply(&given, &take_away(&scope, &given)).expect("applies"),
            every
        );
        let elsewhere = ConfigEdit::Unset {
            path: key("focus.model"),
        };
        assert!(apply(&every, &[elsewhere]).is_err());
    }
}
