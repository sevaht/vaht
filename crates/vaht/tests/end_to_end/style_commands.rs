//! `vaht style`: the files of styles and of their options' choices, listed,
//! written, changed and removed from a script.

use std::path::Path;

use vaht_ipc::{Reply, Request, StyleFileDescription};
use vaht_test_support::HeadlessVaht;

use crate::common::{EXECUTABLE, done, refused, request};

/// Returns what vaht says of the style file `name`, if there is one.
fn listed(vaht: &HeadlessVaht, name: &str) -> Option<StyleFileDescription> {
    let reply = request(vaht, &Request::StyleFiles {});
    let Reply::StyleFiles { files } = reply else {
        panic!("not style files: {reply:?}");
    };
    files.into_iter().find(|file| file.name.to_string() == name)
}

#[test]
fn a_palette_is_added_used_changed_and_removed() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "settings.toml",
            "style_variant = \"mine\"\n[style_variants.classic.mine]\n",
        )],
    );
    let option = "style_variants.classic.mine.style_options.palette";
    let palette = vaht.config_directory().join("given.json");
    std::fs::write(&palette, r##"{"mid": "#334455", "group": "Mine"}"##)
        .expect("a test's temporary directory takes files");
    let palette = palette.to_str().expect("the test's paths are UTF-8");
    done(&vaht, &["style", "put", "palette/dusk", palette]);
    done(&vaht, &["config", "set", option, "dusk"]);
    let file = listed(&vaht, "palette/dusk").expect("it was written");
    assert!(file.is_yours && file.is_in_use && !file.is_installed);
    let options = done(&vaht, &["style", "options"]);
    assert!(options.contains("*dusk"), "{options}");

    done(&vaht, &["style", "set", "palette/dusk", "mid", "#556677"]);
    assert_eq!(
        done(&vaht, &["style", "export", "palette/dusk"]),
        "mid = \"#556677\"\ngroup = \"Mine\"\n"
    );
    let error = refused(&vaht, &["style", "set", "palette/dusk", "mdi", "red"]);
    assert!(error.contains("mdi"), "{error}");

    let error = refused(&vaht, &["style", "remove", "palette/dusk"]);
    assert!(error.contains("palette/dusk is in use"), "{error}");
    done(&vaht, &["config", "unset", option]);
    done(&vaht, &["style", "remove", "palette/dusk"]);
    assert_eq!(listed(&vaht, "palette/dusk"), None);
}

#[test]
fn a_style_exported_as_json_is_put_back_as_another() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let json = done(&vaht, &["--json", "style", "export", "classic"]);
    let path = vaht.config_directory().join("given.json");
    std::fs::write(&path, &json).expect("a test's temporary directory takes files");
    let path = path.to_str().expect("the test's paths are UTF-8");
    done(&vaht, &["style", "put", "mine", path]);
    assert_eq!(done(&vaht, &["--json", "style", "export", "mine"]), json);
    let shown = |name| done(&vaht, &["style", "show", name]);
    assert_eq!(shown("mine"), shown("classic"));

    done(&vaht, &["config", "set", "style", "mine"]);
    let error = refused(&vaht, &["style", "remove", "mine"]);
    assert!(error.contains("mine is in use"), "{error}");
}
