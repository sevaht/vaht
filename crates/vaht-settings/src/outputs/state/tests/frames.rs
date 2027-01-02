//! The frames the outputs are drawn in.

use gtk::{gdk, glib};
use vaht_ipc::{AreaDescription, FramePreviewRequest};
use vaht_settings_model::outputs::OutlineNow;

use super::*;

/// How large the outputs are drawn here, in pixels of the window.
const SIZE: [u32; 2] = [200, 120];

/// Asks for the frames around both outputs, as the window does after each
/// change, and returns those vaht was asked for.
fn asked(state: &mut State, link: &FakeLink) -> Vec<FramePreviewRequest> {
    asked_at(state, link, SIZE)
}

/// As [`asked`], with the outputs drawn `size` large.
fn asked_at(state: &mut State, link: &FakeLink, size: [u32; 2]) -> Vec<FramePreviewRequest> {
    state.ask_for_frames(
        &["HDMI-A-1", "DP-2"].map(|connector| FramePlace {
            connector: connector.to_owned(),
            size,
        }),
        1.0,
    );
    painting(link)
}

/// Returns the frames vaht was asked for, and forgets what was sent.
fn painting(link: &FakeLink) -> Vec<FramePreviewRequest> {
    link.sent
        .take()
        .into_iter()
        .filter_map(|command| {
            if let Command::PaintFrame(asked) = command {
                Some(*asked)
            } else {
                None
            }
        })
        .collect()
}

/// Returns a frame of [`SIZE`] whose titlebar is `titlebar_height` tall.
fn picture(titlebar_height: u32) -> FramePicture {
    let texture = gdk::MemoryTexture::new(
        1,
        1,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_static(&[0; 4]),
        4,
    );
    let [width, height] = SIZE;
    FramePicture {
        texture: texture.into(),
        size: SIZE,
        content: AreaDescription {
            x: 0,
            y: titlebar_height.cast_signed(),
            width: width.cast_signed(),
            height: (height - titlebar_height).cast_signed(),
        },
        complete_size: [100 + titlebar_height, 2 * titlebar_height],
    }
}

/// Tells the window each of `asked` was painted, with a titlebar 20 tall if it
/// is focused and 21 if not.
fn paint(state: &mut State, link: &FakeLink, asked: Vec<FramePreviewRequest>) {
    for asked in asked {
        let picture = picture(if asked.is_focused { 20 } else { 21 });
        link.tell(Update::Frame(Box::new(asked), Some(picture)));
    }
    state.take_updates();
}

/// Returns how tall the titlebar drawn on `connector` is.
fn titlebar(state: &State, connector: &str) -> Option<i32> {
    state.frame_around(connector).map(|frame| frame.content.y)
}

#[test]
fn an_output_whose_first_frame_is_on_its_way_is_not_outlined() {
    let (mut state, link) = window();
    let is_outlined = |state: &State| state.faces().iter().any(|face| face.is_outlined);
    let asked = asked(&mut state, &link);
    assert!(state.awaits_frames());
    assert!(!is_outlined(&state));
    for asked in asked {
        link.tell(Update::Frame(Box::new(asked), None));
    }
    state.take_updates();
    assert!(!state.awaits_frames());
    assert!(is_outlined(&state), "none can be painted");
}

#[test]
fn each_outputs_frame_is_asked_for_once_in_its_own_style_with_the_focus_and_without() {
    let mut reading = reading(&json!({ "image": "~/sky.png" }));
    let look: Look = serde_json::from_value(json!({
        "style": "dark",
        "outputs": { "DP-2": { "style": "light", "style_variant": "sea" } },
    }))
    .expect("the test's JSON has the type's shape");
    reading.settings.current_look = look.clone();
    reading.settings.general_look = look;
    reading.settings.style_variants.all = serde_json::from_value(json!({
        "light": { "sea": { "style_options": { "palette": "blue" } } },
    }))
    .expect("the test's JSON has the type's shape");
    let (mut state, link) = window_of(reading);
    let asked_for: Vec<_> = asked(&mut state, &link)
        .into_iter()
        .map(|asked| {
            assert_eq!(asked.output.as_deref(), Some(&*asked.title));
            assert_eq!(asked.size, SIZE);
            let palette = asked.style_options.get("palette").cloned();
            (asked.title, asked.style, palette, asked.is_focused)
        })
        .collect();
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        asked_for,
        [
            ("HDMI-A-1".to_owned(), named("dark"), None, true),
            ("HDMI-A-1".to_owned(), named("dark"), None, false),
            ("DP-2".to_owned(), named("light"), named("blue"), true),
            ("DP-2".to_owned(), named("light"), named("blue"), false),
        ]
    );
    assert_eq!(asked(&mut state, &link), []);
}

#[test]
fn the_output_selected_looks_focused_and_selecting_another_asks_for_nothing() {
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    assert_eq!(titlebar(&state, "HDMI-A-1"), None, "nothing painted yet");
    paint(&mut state, &link, frames);
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(20));
    assert_eq!(titlebar(&state, "DP-2"), Some(21));
    act(&mut state, |state| state.select_output("DP-2"));
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(21));
    assert_eq!(titlebar(&state, "DP-2"), Some(20));
    assert_eq!(asked(&mut state, &link), []);
}

#[test]
fn an_output_has_to_be_as_large_as_either_look_of_its_frame_needs() {
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    assert_eq!(state.complete_places(), [], "nothing painted yet");
    paint(&mut state, &link, frames);
    // The look without the focus has the taller titlebar.
    let places = ["HDMI-A-1", "DP-2"].map(|connector| FramePlace {
        connector: connector.to_owned(),
        size: [121, 42],
    });
    assert_eq!(state.complete_places(), places);
    // Kept while the frames are painted for that size, so it does not shrink.
    asked_at(&mut state, &link, [121, 42]);
    assert!(state.awaits_frames());
    assert_eq!(state.complete_places(), places);
}

#[test]
fn a_frame_stays_until_the_one_that_takes_its_place_is_painted() {
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    paint(&mut state, &link, frames.clone());
    let larger = asked_at(&mut state, &link, [300, 180]);
    assert_eq!(larger.len(), 4);
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(20));
    // One no longer wanted, come late, changes nothing.
    link.tell(Update::Frame(Box::new(frames[0].clone()), Some(picture(5))));
    state.take_updates();
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(20));
    link.tell(Update::Frame(Box::new(larger[0].clone()), Some(picture(7))));
    state.take_updates();
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(7));
}

#[test]
fn the_frames_are_painted_again_when_the_configuration_changed() {
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    paint(&mut state, &link, frames.clone());
    link.sent.take();
    link.tell(Update::Reading(Box::new(reading(
        &json!({ "image": "~/sky.png" }),
    ))));
    state.take_updates();
    assert_eq!(painting(&link), frames);
    assert_eq!(titlebar(&state, "HDMI-A-1"), Some(20), "shown until then");
}

#[test]
fn an_output_whose_style_hides_it_or_cannot_be_drawn_has_no_frame() {
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    let half = SIZE[1] / 2;
    for (painted, shown) in [
        (Some(picture(half)), true),
        (Some(picture(half + 1)), false),
        (Some(picture(10)), true),
        (None, false),
    ] {
        link.tell(Update::Frame(Box::new(frames[0].clone()), painted));
        state.take_updates();
        assert_eq!(titlebar(&state, "HDMI-A-1").is_some(), shown);
    }
}

#[test]
fn a_selected_output_with_a_frame_is_outlined_only_if_the_settings_ask() {
    let outlined = |state: &State| -> Vec<String> {
        state
            .faces()
            .into_iter()
            .filter(|face| face.is_outlined)
            .map(|face| face.connector)
            .collect()
    };
    let (mut state, link) = window();
    let frames = asked(&mut state, &link);
    assert_eq!(outlined(&state), [""; 0], "its frame is on its way");
    paint(&mut state, &link, frames);
    assert_eq!(outlined(&state), [""; 0], "its frame looks focused");
    let mut reading = reading(&json!({ "image": "~/sky.png" }));
    reading.settings.outline = OutlineNow {
        is_on: true,
        is_unsaved: true,
    };
    link.tell(Update::Reading(Box::new(reading)));
    state.take_updates();
    assert_eq!(outlined(&state), ["HDMI-A-1"], "asked for");
    assert_eq!(state.unsaved_list(), "outline");
    assert!(state.can_save());
}

#[test]
fn outlining_is_set_in_the_settings_and_turning_it_off_takes_it_out() {
    const KEY: &str = "outputs_picture.outline_selected";
    let (mut state, link) = window();
    act(&mut state, |state| state.set_outlined(false));
    assert_eq!(edits_sent(&link), [], "as it is already");
    act(&mut state, |state| state.set_outlined(true));
    assert_eq!(edits_sent(&link), [set(KEY, json!(true))]);
    let mut outlined = reading(&json!({ "image": "~/sky.png" }));
    outlined.settings.outline.is_on = true;
    let (mut state, link) = window_of(outlined);
    act(&mut state, |state| state.set_outlined(false));
    assert_eq!(edits_sent(&link), [ConfigEdit::Unset { path: key(KEY) }]);
}
