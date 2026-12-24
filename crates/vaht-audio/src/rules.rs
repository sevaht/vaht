//! A profile's audio rules, as `outputs.toml` says them.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// Returns vaht's configuration directory: `directory` if given, else
/// `$XDG_CONFIG_HOME/vaht`, else `~/.config/vaht`.
///
/// # Errors
///
/// Returns an error if none of those can be found.
pub fn configuration_directory(directory: Option<&Path>) -> Result<PathBuf> {
    if let Some(directory) = directory {
        return Ok(directory.to_path_buf());
    }
    vaht_ipc::places::vaht_directories()
        .get_config_home()
        .context("neither XDG_CONFIG_HOME nor HOME says where the configuration is")
}

/// Returns the `audio` patterns of the profile `profile` in `outputs.toml`'s
/// text.
///
/// It is empty if the profile has none, or is not there.
///
/// # Errors
///
/// Returns an error if the text is not TOML, or an `audio` is not a list of
/// text.
pub fn audio_of(outputs_toml: &str, profile: &str) -> Result<Vec<String>> {
    let table: toml::Table = outputs_toml.parse().context("outputs.toml is not TOML")?;
    let Some(profiles) = table.get("profile").and_then(toml::Value::as_array) else {
        return Ok(Vec::new());
    };
    let Some(found) = profiles
        .iter()
        .find(|candidate| candidate.get("name").and_then(toml::Value::as_str) == Some(profile))
    else {
        return Ok(Vec::new());
    };
    let Some(audio) = found.get("audio") else {
        return Ok(Vec::new());
    };
    let Some(audio) = audio.as_array() else {
        bail!("`audio` of the profile `{profile}` is a list of patterns");
    };
    audio
        .iter()
        .map(|pattern| {
            pattern
                .as_str()
                .map(str::to_owned)
                .with_context(|| format!("`audio` of the profile `{profile}` holds only text"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"
[[profile]]
name = "single"
audio = ['alsa_output\.pci-.*\.analog-stereo', "alsa_output.usb"]
outputs = []

[[profile]]
name = "bare"
outputs = []
"#;

    #[test]
    fn a_profiles_patterns_are_read_and_a_profile_without_any_has_none() {
        assert_eq!(
            audio_of(TEXT, "single").expect("the test's outputs file is well-formed"),
            [r"alsa_output\.pci-.*\.analog-stereo", "alsa_output.usb"]
        );
        let none: [&str; 0] = [];
        assert_eq!(
            audio_of(TEXT, "bare").expect("the test's outputs file is well-formed"),
            none
        );
        assert_eq!(
            audio_of(TEXT, "nothing").expect("the test's outputs file is well-formed"),
            none
        );
        assert_eq!(
            audio_of("", "single").expect("the test's outputs file is well-formed"),
            none
        );
    }

    #[test]
    fn what_is_not_a_list_of_text_is_an_error() {
        assert!(audio_of("[[profile]]\nname = \"x\"\naudio = 3\n", "x").is_err());
        assert!(audio_of("[[profile]]\nname = \"x\"\naudio = [1]\n", "x").is_err());
        assert!(audio_of("[[profile", "x").is_err());
    }

    #[test]
    fn the_directory_is_the_one_given() {
        assert_eq!(
            configuration_directory(Some(Path::new("/tmp/x")))
                .expect("a directory given is used as it is"),
            Path::new("/tmp/x")
        );
    }
}
